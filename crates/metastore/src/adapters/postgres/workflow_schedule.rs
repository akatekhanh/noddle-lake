//! WorkflowSchedule over the scheduler pool (role lake_scheduler, migration
//! 0011): reads which schedules are due and which runs are active across
//! tenants. It changes nothing; each item is handled in its tenant's own
//! transaction.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use super::workflows::limit;
use crate::ports::workflows::{WorkItem, WorkflowSchedule};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

pub struct PgWorkflowSchedule {
    pool: PgPool,
}

impl PgWorkflowSchedule {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`).
    pub fn new(pool: PgPool) -> Self {
        PgWorkflowSchedule { pool }
    }
}

fn item(
    (account_id, workspace_id, workflow_id, run_id): (Uuid, Uuid, Uuid, Option<Uuid>),
) -> WorkItem {
    WorkItem {
        tenant: Tenant {
            account_id,
            workspace_id,
        },
        workflow_id,
        run_id,
    }
}

#[async_trait]
impl WorkflowSchedule for PgWorkflowSchedule {
    async fn due(&self, now: DateTime<Utc>, n: usize) -> AppResult<Vec<WorkItem>> {
        let rows: Vec<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT s.account_id, s.workspace_id, s.workflow_id, NULL::uuid FROM workflow_schedules s \
             JOIN workflows w ON w.id = s.workflow_id \
             WHERE NOT w.paused AND (s.kind = 'table_update' OR s.next_fire_at <= $1) \
             ORDER BY s.next_fire_at NULLS LAST LIMIT $2",
        )
        .bind(now)
        .bind(limit(n))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(item).collect())
    }

    async fn active_runs(&self, n: usize) -> AppResult<Vec<WorkItem>> {
        let rows: Vec<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT account_id, workspace_id, workflow_id, id FROM workflow_runs \
             WHERE state IN ('queued', 'running') ORDER BY created_at LIMIT $1",
        )
        .bind(limit(n))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(item).collect())
    }

    async fn run_of_job(&self, job: Uuid) -> AppResult<Option<WorkItem>> {
        let row: Option<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT r.account_id, r.workspace_id, r.workflow_id, r.id FROM workflow_task_jobs t \
             JOIN workflow_runs r ON r.id = t.run_id WHERE t.job_id = $1 LIMIT 1",
        )
        .bind(job)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(row.map(item))
    }
}
