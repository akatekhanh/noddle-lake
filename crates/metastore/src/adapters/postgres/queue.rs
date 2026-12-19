//! JobQueue over the jobs table, as role lake_scheduler (migration 0002):
//! the one actor allowed to see jobs of every tenant. Claims lock the row
//! with FOR UPDATE SKIP LOCKED, so two agents racing for one job cannot both
//! win (AC-JOB-01).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::db_err;
use super::jobs::{JOB_COLS, JobRow, update_job};
use crate::domain::compute::lifecycle::ComputeAdmission;
use crate::domain::job_ai::AiUsage;
use crate::domain::{Job, JobKind, JobStatus};
use crate::ports::{Completion, JobLock, JobQueue, LockWait, Placement};
use lake_kernel::application::AppResult;

pub struct PgJobQueue {
    pool: PgPool,
}

impl PgJobQueue {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`).
    pub fn new(pool: PgPool) -> Self {
        PgJobQueue { pool }
    }
}

struct PgJobLock {
    tx: Transaction<'static, Postgres>,
    job: Uuid,
}

/// A pending job is offered only when its compute (if it has one) is a
/// running managed compute with a free worker for it: fewer than
/// max_workers of its jobs run or wait ahead of it (FIFO, business-spec
/// compute.rules). Jobs queued before phase 6 have no compute.
const COMPUTE_ADMITS: &str = "(j.compute_id IS NULL OR EXISTS (\
     SELECT 1 FROM computes c WHERE c.id = j.compute_id AND c.state = 'running' \
     AND c.run_mode = 'managed' AND (SELECT count(*) FROM jobs o WHERE o.compute_id = c.id \
     AND (o.status = 'running' OR (o.status = 'pending' AND o.attempt < o.max_attempts \
     AND (o.created_at, o.id) < (j.created_at, j.id)))) < c.max_workers))";

fn kind_names(kinds: &[JobKind]) -> Vec<&'static str> {
    kinds.iter().map(|k| k.as_str()).collect()
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[async_trait]
impl JobQueue for PgJobQueue {
    async fn pending(
        &self,
        plane: Uuid,
        kinds: &[JobKind],
        max: usize,
    ) -> AppResult<Vec<(Uuid, JobKind)>> {
        let sql = format!(
            "SELECT j.id, j.kind FROM jobs j JOIN workspaces w ON w.id = j.workspace_id \
             JOIN accounts a ON a.id = j.account_id \
             WHERE j.status = 'pending' AND j.kind = ANY($1) AND j.attempt < j.max_attempts \
             AND w.data_plane_id = $3 AND a.status IN ('trial', 'active', 'closing') AND {COMPUTE_ADMITS} \
             ORDER BY j.created_at LIMIT $2"
        );
        let rows: Vec<(Uuid, String)> = sqlx::query_as(&sql)
            .bind(kind_names(kinds))
            .bind(limit(max))
            .bind(plane)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.into_iter()
            .map(|(id, kind)| Ok((id, JobKind::parse(&kind)?)))
            .collect()
    }

    async fn placement(&self, id: Uuid) -> AppResult<Option<Placement>> {
        let row: Option<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
            "SELECT j.account_id, a.status, w.data_plane_id FROM jobs j \
             JOIN accounts a ON a.id = j.account_id JOIN workspaces w ON w.id = j.workspace_id WHERE j.id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(account_id, status, data_plane_id)| Placement {
            account_id,
            account_active: status == "active" || status == "trial",
            account_closing: status == "closing",
            data_plane_id,
        }))
    }

    async fn lock(&self, id: Uuid, wait: LockWait) -> AppResult<Option<(Job, Box<dyn JobLock>)>> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let suffix = match wait {
            LockWait::Skip => "FOR UPDATE SKIP LOCKED",
            LockWait::Wait => "FOR UPDATE",
        };
        let sql = format!("SELECT {JOB_COLS} FROM jobs WHERE id = $1 {suffix}");
        let row: Option<JobRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let job = Job::try_from(row)?;
        Ok(Some((job, Box::new(PgJobLock { tx, job: id }))))
    }

    async fn renew(&self, agent: &str, ids: &[Uuid], until: DateTime<Utc>) -> AppResult<Vec<Uuid>> {
        let rows: Vec<(Uuid,)> = sqlx::query_as(
            "UPDATE jobs SET lease_expires_at = $3 WHERE id = ANY($1) AND claimed_by = $2 AND status = 'running' \
             RETURNING id",
        )
        .bind(ids)
        .bind(agent)
        .bind(until)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn statuses(&self, ids: &[Uuid]) -> AppResult<Vec<(Uuid, JobStatus)>> {
        let rows: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, status FROM jobs WHERE id = ANY($1)")
                .bind(ids)
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        rows.into_iter()
            .map(|(id, s)| Ok((id, JobStatus::parse(&s)?)))
            .collect()
    }

    async fn expired(&self, now: DateTime<Utc>) -> AppResult<Vec<Uuid>> {
        let rows: Vec<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM jobs WHERE status = 'running' AND lease_expires_at < $1 ORDER BY lease_expires_at LIMIT 500",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn record_ai_usage(
        &self,
        agent: &str,
        id: Uuid,
        attempt: u32,
        usage: AiUsage,
    ) -> AppResult<bool> {
        let value = serde_json::to_value(usage)
            .map_err(|e| lake_kernel::application::AppError::internal(format!("ai usage: {e}")))?;
        let done = sqlx::query(
            "UPDATE jobs SET ai_usage = $4 WHERE id = $1 AND claimed_by = $2 AND status = 'running' \
             AND ($3 = 0 OR attempt = $3)",
        )
        .bind(id)
        .bind(agent)
        .bind(i64::from(attempt))
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }
}

#[async_trait]
impl JobLock for PgJobLock {
    async fn save(mut self: Box<Self>, job: &Job, effect: Option<Completion>) -> AppResult<()> {
        update_job(&mut self.tx, job).await?;
        if let Some(effect) = effect {
            let changed = apply(&mut self.tx, job.workspace_id, effect).await?;
            if changed == 0 {
                tracing::debug!(job = %job.id, "completion changed no record of the job's workspace");
            }
        }
        self.tx.commit().await.map_err(db_err)
    }

    async fn compute(&mut self) -> AppResult<Option<ComputeAdmission>> {
        super::fleet::admission(&mut self.tx, self.job).await
    }
}

/// The row a completed job changes; the guards keep a late, older result
/// from overwriting a newer one. lake_scheduler sees every tenant's rows, so
/// each update is pinned to the job's own workspace (P-TENANT-01): a job can
/// only ever touch the record of its workspace that it names.
async fn apply(
    tx: &mut Transaction<'static, Postgres>,
    workspace: Uuid,
    effect: Completion,
) -> AppResult<u64> {
    let query = match effect {
        Completion::SystemExported {
            job_id,
            table,
            to_cursor,
        } => return exported(tx, (job_id, workspace), table, to_cursor).await,
        Completion::Served(s) => sqlx::query(
            "UPDATE marts SET served_snapshot_id = $3, refreshed_at = now() \
             WHERE id = $1 AND workspace_id = $2 AND (served_snapshot_id IS DISTINCT FROM $3)",
        )
        .bind(s.mart_id)
        .bind(workspace)
        .bind(s.snapshot_id),
        Completion::Synced {
            synced_table_id,
            snapshot_id,
        } => sqlx::query(
            "UPDATE synced_tables SET synced_snapshot_id = $3, synced_at = now() \
             WHERE id = $1 AND workspace_id = $2",
        )
        .bind(synced_table_id)
        .bind(workspace)
        .bind(snapshot_id),
        Completion::Provisioned { instance_id } => {
            let from = ["PROVISIONING", "STARTING"];
            instance_state((instance_id, workspace), "AVAILABLE", &from)
        }
        Completion::Stopped { instance_id } => {
            instance_state((instance_id, workspace), "STOPPED", &["STOPPING"])
        }
        Completion::FeedApplied {
            change_feed_id,
            lsn,
        } => sqlx::query(
            "UPDATE change_feeds SET applied_lsn = $3 WHERE id = $1 AND workspace_id = $2 \
             AND (applied_lsn IS NULL OR applied_lsn::pg_lsn <= $3::pg_lsn)",
        )
        .bind(change_feed_id)
        .bind(workspace)
        .bind(lsn),
        Completion::VectorSynced {
            index_id,
            snapshot_id,
            indexed_rows,
        } => sqlx::query(
            "UPDATE vector_indexes SET status = 'ONLINE', last_synced_snapshot = $3, \
             indexed_rows = $4, synced_at = now() WHERE id = $1 AND workspace_id = $2",
        )
        .bind(index_id)
        .bind(workspace)
        .bind(snapshot_id)
        .bind(indexed_rows),
    };
    let done = query.execute(&mut **tx).await.map_err(db_err)?;
    Ok(done.rows_affected())
}

/// A database instance moves to `to`, only from one of `from` (a stop or
/// start that a newer one replaced leaves it alone).
fn instance_state(
    (id, workspace): (Uuid, Uuid),
    to: &'static str,
    from: &[&'static str],
) -> sqlx::query::Query<'static, Postgres, sqlx::postgres::PgArguments> {
    sqlx::query(
        "UPDATE database_instances SET state = $3 WHERE id = $1 AND workspace_id = $2 \
         AND state = ANY($4)",
    )
    .bind(id)
    .bind(workspace)
    .bind(to)
    .bind(from.to_vec())
}

/// A system_export job merged its batch: the table's cursor, of the job's
/// own account, moves to the end of the range and never back.
async fn exported(
    tx: &mut Transaction<'static, Postgres>,
    (job, workspace): (Uuid, Uuid),
    table: &str,
    to_cursor: i64,
) -> AppResult<u64> {
    let done = sqlx::query(
        "INSERT INTO system_exports (account_id, table_name, export_cursor, last_exported_at) \
         SELECT account_id, $3, $4, now() FROM jobs WHERE id = $1 AND workspace_id = $2 \
         ON CONFLICT (account_id, table_name) DO UPDATE SET \
         export_cursor = GREATEST(system_exports.export_cursor, EXCLUDED.export_cursor), \
         last_exported_at = now()",
    )
    .bind(job)
    .bind(workspace)
    .bind(table)
    .bind(to_cursor)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(done.rows_affected())
}
