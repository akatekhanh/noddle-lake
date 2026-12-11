//! Tuple outbox: entries commit with the rows they derive from; the relay
//! applies them in id order, batch by batch, through a TupleWriter.
//!
//! A batch the authorization store refuses as invalid (TuplesRejected) is
//! dead-lettered (migration 0007: dead_at, dead_reason, and applied_at so it
//! leaves the queue) with an error log line, and the batches after it still
//! apply. Any other failure stops the flush and is retried later, in order.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use sqlx::PgPool;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err, tenant_tx};
use crate::application::AppResult;
use crate::domain::tuple::net_effect;
use crate::domain::{RelationTuple, Tenant, TupleOp};
use crate::ports::{OutboxRelay, TupleOutbox, TupleWriter, TuplesRejected};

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
        PgOutboxRelay { pool, writer }
    }

    /// Retry anything a synchronous flush left behind (crash, store outage).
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
                            if let Err(e) = self.flush(id).await {
                                tracing::warn!(account = %id, error = %e, "outbox relay retry failed");
                            }
                        }
                    }
                    Err(e) => tracing::warn!(error = %e, "outbox relay cannot list accounts"),
                }
            }
        })
    }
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
            let Err(e) = self.writer.apply(&writes, &deletes).await else {
                out.applied.extend(ids);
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
    async fn flush(&self, account_id: Uuid) -> AppResult<()> {
        let tenant = Tenant {
            account_id,
            workspace_id: Uuid::nil(),
        };
        let mut tx = tenant_tx(&self.pool, tenant).await?;
        // One relay per account at a time keeps tuple operations in commit order.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('noddle-lake:outbox:' || $1::text))")
            .bind(account_id)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        let entries: Vec<Entry> = sqlx::query_as(
            "SELECT id, batch_id, op, fga_user, relation, object FROM fga_outbox WHERE applied_at IS NULL ORDER BY id",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let drained = self.drain(account_id, &entries).await;
        mark(&mut tx, &drained).await?;
        tx.commit().await.map_err(db_err)?;
        match drained.failure {
            Some(e) => Err(e.context("applying outbox tuples").into()),
            None => Ok(()),
        }
    }
}
