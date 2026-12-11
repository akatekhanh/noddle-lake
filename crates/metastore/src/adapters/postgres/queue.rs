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
use crate::application::AppResult;
use crate::domain::{Job, JobKind, JobStatus};
use crate::ports::{Completion, JobLock, JobQueue, LockWait};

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
}

fn kind_names(kinds: &[JobKind]) -> Vec<&'static str> {
    kinds.iter().map(|k| k.as_str()).collect()
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[async_trait]
impl JobQueue for PgJobQueue {
    async fn pending(&self, kinds: &[JobKind], max: usize) -> AppResult<Vec<(Uuid, JobKind)>> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, kind FROM jobs WHERE status = 'pending' AND kind = ANY($1) AND attempt < max_attempts \
             ORDER BY created_at LIMIT $2",
        )
        .bind(kind_names(kinds))
        .bind(limit(max))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(id, kind)| Ok((id, JobKind::parse(&kind)?)))
            .collect()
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
        Ok(Some((job, Box::new(PgJobLock { tx }))))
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
        Completion::Provisioned { instance_id } => sqlx::query(
            "UPDATE database_instances SET state = 'AVAILABLE' WHERE id = $1 AND workspace_id = $2",
        )
        .bind(instance_id)
        .bind(workspace),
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
    };
    let done = query.execute(&mut **tx).await.map_err(db_err)?;
    Ok(done.rows_affected())
}
