//! Tuple outbox: entries commit with the rows they derive from; the relay
//! applies them in id order, batch by batch, through a TupleWriter.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use sqlx::PgPool;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err, tenant_tx};
use crate::application::AppResult;
use crate::domain::tuple::net_effect;
use crate::domain::{RelationTuple, Tenant, TupleOp};
use crate::ports::{OutboxRelay, TupleOutbox, TupleWriter};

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
        let mut applied: Vec<i64> = Vec::new();
        let mut failure = None;
        for batch in entries.chunk_by(|a, b| a.batch_id == b.batch_id) {
            let ops: Vec<TupleOp> = batch
                .iter()
                .map(|e| {
                    let t = RelationTuple::new(&e.fga_user, &e.relation, &e.object);
                    if e.op == "write" {
                        TupleOp::Write(t)
                    } else {
                        TupleOp::Delete(t)
                    }
                })
                .collect();
            let (writes, deletes) = net_effect(&ops);
            if let Err(e) = self.writer.apply(&writes, &deletes).await {
                failure = Some(e);
                break;
            }
            applied.extend(batch.iter().map(|e| e.id));
        }
        if !applied.is_empty() {
            sqlx::query("UPDATE fga_outbox SET applied_at = now() WHERE id = ANY($1)")
                .bind(&applied)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        match failure {
            Some(e) => Err(e.context("applying outbox tuples").into()),
            None => Ok(()),
        }
    }
}
