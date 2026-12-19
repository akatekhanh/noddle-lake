//! Tuple outbox: entries commit with the rows they derive from; the relay
//! applies them in id order, batch by batch, through a TupleWriter.
//!
//! A batch the authorization store refuses as invalid (TuplesRejected) is
//! dead-lettered (migration 0007: dead_at, dead_reason, and applied_at so it
//! leaves the queue) with an error log line, and the batches after it still
//! apply. Any other failure stops the flush and is retried later, in order,
//! by the background relay with a per-account backoff (outbox_retry); an
//! account that has no authorization store has its pending entries
//! dead-lettered after outbox_retry::DEAD_AFTER attempts. Rows are never
//! deleted.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use sqlx::PgPool;
use uuid::Uuid;

use super::outbox_retry::{DEAD_AFTER, Retries, worth_a_warning};
use super::{PgUnitOfWork, db_err, tenant_tx};
use lake_kernel::application::AppResult;
use lake_kernel::domain::tuple::net_effect;
use lake_kernel::domain::{RelationTuple, Tenant, TupleOp};
use lake_kernel::ports::{NoAuthzStore, OutboxRelay, TupleOutbox, TupleWriter, TuplesRejected};

#[async_trait]
impl TupleOutbox for PgUnitOfWork {
    async fn enqueue(&mut self, ops: &[TupleOp]) -> AppResult<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let batch = Uuid::new_v4();
        for op in ops {
            let (kind, t) = match op {
                TupleOp::Write(t) => ("write", t),
                TupleOp::Delete(t) => ("delete", t),
            };
            sqlx::query(
                "INSERT INTO fga_outbox (account_id, batch_id, op, fga_user, relation, object) VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(self.tenant.account_id)
            .bind(batch)
            .bind(kind)
            .bind(&t.subject)
            .bind(&t.relation)
            .bind(&t.object)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        }
        Ok(())
    }
}

pub struct PgOutboxRelay {
    pool: PgPool,
    writer: Arc<dyn TupleWriter>,
    retries: Retries,
    /// Entries dead-lettered because their account has no store, since start.
    dead_lettered: AtomicU64,
}

#[derive(sqlx::FromRow)]
struct Entry {
    id: i64,
    batch_id: Uuid,
    op: String,
    fga_user: String,
    relation: String,
    object: String,
}

impl PgOutboxRelay {
    pub fn new(pool: PgPool, writer: Arc<dyn TupleWriter>) -> Self {
        PgOutboxRelay {
            pool,
            writer,
            retries: Retries::default(),
            dead_lettered: AtomicU64::new(0),
        }
    }

    /// Entries dead-lettered since start because their account had no
    /// authorization store (the crate has no metrics endpoint; the error
    /// log line carries it too).
    pub fn dead_lettered(&self) -> u64 {
        self.dead_lettered.load(Ordering::Relaxed)
    }

    /// Retry anything a synchronous flush left behind (crash, store outage),
    /// each account at its own backoff.
    pub fn spawn_background(self: Arc<Self>, every: Duration) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                let accounts: Result<Vec<(Uuid,)>, _> = sqlx::query_as("SELECT id FROM accounts")
                    .fetch_all(&self.pool)
                    .await;
                match accounts {
                    Ok(ids) => {
                        for (id,) in ids {
                            if self.retries.due(id, Instant::now()) {
                                self.retry(id).await;
                            }
                        }
                    }
                    Err(e) => tracing::warn!(error = %e, "outbox relay cannot list accounts"),
                }
            }
        })
    }

    /// One background attempt for `account`, with its backoff.
    async fn retry(&self, account: Uuid) {
        let failure = match self.drain_account(account).await {
            Ok((_, None)) => return self.retries.succeeded(account),
            Ok((_, Some(e))) => e,
            Err(e) => anyhow::anyhow!("{e}"),
        };
        let (failures, wait) = self.retries.failed(account, Instant::now());
        let no_store = failure.downcast_ref::<NoAuthzStore>().is_some();
        if no_store && failures >= DEAD_AFTER {
            return self.dead_letter_all(account, failures).await;
        }
        log_failure(account, failures, wait, &failure);
    }

    /// Dead-letter every pending entry of an account that has no store.
    async fn dead_letter_all(&self, account: Uuid, attempts: u32) {
        let reason = NoAuthzStore(account).to_string();
        let entries = match self.mark_all_dead(account, &reason).await {
            Ok(entries) => entries,
            Err(e) => {
                return log_failure(account, attempts, Duration::ZERO, &anyhow::anyhow!("{e}"));
            }
        };
        let total = self.dead_lettered.fetch_add(entries, Ordering::Relaxed) + entries;
        tracing::error!(
            account = %account,
            entries,
            attempts,
            total_dead_lettered = total,
            "outbox entries dead-lettered: the account has no authorization store"
        );
        self.retries.succeeded(account);
    }

    async fn mark_all_dead(&self, account_id: Uuid, reason: &str) -> AppResult<u64> {
        let mut tx = self.locked_tx(account_id).await?;
        let done = sqlx::query(
            "UPDATE fga_outbox SET applied_at = now(), dead_at = now(), dead_reason = $1 WHERE applied_at IS NULL",
        )
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(done.rows_affected())
    }

    /// The account's transaction, holding its relay lock: one relay per
    /// account at a time keeps tuple operations in commit order.
    async fn locked_tx(
        &self,
        account_id: Uuid,
    ) -> AppResult<sqlx::Transaction<'static, sqlx::Postgres>> {
        let tenant = Tenant {
            account_id,
            workspace_id: Uuid::nil(),
        };
        let mut tx = tenant_tx(&self.pool, tenant).await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('noddle-lake:outbox:' || $1::text))")
            .bind(account_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        Ok(tx)
    }

    /// Apply what is pending: the operations applied, and the error that
    /// stopped the flush, if any.
    async fn drain_account(
        &self,
        account_id: Uuid,
    ) -> AppResult<(Vec<TupleOp>, Option<anyhow::Error>)> {
        let mut tx = self.locked_tx(account_id).await?;
        let entries: Vec<Entry> = sqlx::query_as(
            "SELECT id, batch_id, op, fga_user, relation, object FROM fga_outbox WHERE applied_at IS NULL ORDER BY id",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let drained = self.drain(account_id, &entries).await;
        mark(&mut tx, &drained).await?;
        tx.commit().await.map_err(db_err)?;
        Ok((drained.ops, drained.failure))
    }
}

/// A warning on the attempts that double the count, else a debug line.
fn log_failure(account: Uuid, failures: u32, wait: Duration, failure: &anyhow::Error) {
    if worth_a_warning(failures) {
        warn_failure(account, failures, wait, failure);
    } else {
        tracing::debug!(account = %account, attempts = failures, error = %failure, "outbox relay retry failed");
    }
}

fn warn_failure(account: Uuid, failures: u32, wait: Duration, failure: &anyhow::Error) {
    tracing::warn!(
        account = %account,
        attempts = failures,
        retry_in_secs = wait.as_secs(),
        error = %failure,
        "outbox relay retry failed; backing off"
    );
}

fn ops_of(batch: &[Entry]) -> Vec<TupleOp> {
    batch
        .iter()
        .map(|e| {
            let t = RelationTuple::new(&e.fga_user, &e.relation, &e.object);
            if e.op == "write" {
                TupleOp::Write(t)
            } else {
                TupleOp::Delete(t)
            }
        })
        .collect()
}

/// What one flush did to the pending entries.
#[derive(Default)]
struct Drained {
    applied: Vec<i64>,
    /// The net operations of the applied batches.
    ops: Vec<TupleOp>,
    /// Entry ids of refused batches, with the store's reason.
    dead: Vec<(Vec<i64>, String)>,
    /// The error that stopped the flush (retried later).
    failure: Option<anyhow::Error>,
}

impl PgOutboxRelay {
    async fn drain(&self, account_id: Uuid, entries: &[Entry]) -> Drained {
        let mut out = Drained::default();
        for batch in entries.chunk_by(|a, b| a.batch_id == b.batch_id) {
            let ids: Vec<i64> = batch.iter().map(|e| e.id).collect();
            let (writes, deletes) = net_effect(&ops_of(batch));
            let Err(e) = self.writer.apply(account_id, &writes, &deletes).await else {
                out.applied.extend(ids);
                out.ops.extend(writes.into_iter().map(TupleOp::Write));
                out.ops.extend(deletes.into_iter().map(TupleOp::Delete));
                continue;
            };
            let Some(rejected) = e.downcast_ref::<TuplesRejected>() else {
                out.failure = Some(e);
                break;
            };
            tracing::error!(
                account = %account_id,
                batch = %batch[0].batch_id,
                entries = ids.len(),
                reason = %rejected,
                "outbox batch refused by the authorization store; dead-lettered"
            );
            out.dead.push((ids, rejected.0.clone()));
        }
        out
    }
}

async fn mark(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    drained: &Drained,
) -> AppResult<()> {
    if !drained.applied.is_empty() {
        sqlx::query("UPDATE fga_outbox SET applied_at = now() WHERE id = ANY($1)")
            .bind(&drained.applied)
            .execute(&mut **tx)
            .await
            .map_err(db_err)?;
    }
    for (ids, reason) in &drained.dead {
        sqlx::query(
            "UPDATE fga_outbox SET applied_at = now(), dead_at = now(), dead_reason = $2 WHERE id = ANY($1)",
        )
        .bind(ids)
        .bind(reason)
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
    }
    Ok(())
}

#[async_trait]
impl OutboxRelay for PgOutboxRelay {
    async fn flush(&self, account_id: Uuid) -> AppResult<Vec<TupleOp>> {
        match self.drain_account(account_id).await? {
            (_, Some(e)) => Err(e.context("applying outbox tuples").into()),
            (ops, None) => {
                self.retries.succeeded(account_id);
                Ok(ops)
            }
        }
    }
}
