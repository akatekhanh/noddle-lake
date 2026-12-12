//! WorkflowRepository, definition half: workflows, their ACL rows and
//! schedules (migration 0011; RLS scopes every statement to the tenant's
//! workspace). Runs live in `workflow_runs`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::AclLevel;
use crate::domain::workflow::{
    Schedule, TriggerKind, Workflow, WorkflowKey, WorkflowRun, WorkflowSettings,
};
use crate::ports::workflows::{RunQuery, WorkflowRepository};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::StoredSubject;

pub(super) fn corrupt(e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("stored workflow row is invalid: {e}"))
}

pub(super) fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

const WORKFLOW_COLS: &str =
    "id, workspace_id, owner, run_as, settings, paused, created_at, created_by, updated_at";

#[derive(sqlx::FromRow)]
struct WorkflowRow {
    id: Uuid,
    workspace_id: Uuid,
    owner: String,
    run_as: String,
    settings: Value,
    paused: bool,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: DateTime<Utc>,
}

impl WorkflowRow {
    fn into_domain(self) -> AppResult<Workflow> {
        let settings: WorkflowSettings = serde_json::from_value(self.settings).map_err(corrupt)?;
        Ok(Workflow {
            id: self.id,
            workspace_id: self.workspace_id,
            owner: self.owner,
            run_as: self.run_as,
            settings,
            paused: self.paused,
            created_at: self.created_at,
            created_by: self.created_by,
            updated_at: self.updated_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct ScheduleRow {
    workflow_id: Uuid,
    kind: String,
    next_fire_at: Option<DateTime<Utc>>,
    last_fired_at: Option<DateTime<Utc>>,
    watched: Value,
    pending_since: Option<DateTime<Utc>>,
}

impl ScheduleRow {
    fn into_domain(self) -> AppResult<Schedule> {
        let watched: BTreeMap<String, i64> =
            serde_json::from_value(self.watched).map_err(corrupt)?;
        Ok(Schedule {
            workflow_id: self.workflow_id,
            kind: TriggerKind::parse(&self.kind).map_err(corrupt)?,
            next_fire_at: self.next_fire_at,
            last_fired_at: self.last_fired_at,
            watched,
            pending_since: self.pending_since,
        })
    }
}

const SCHEDULE_COLS: &str =
    "workflow_id, kind, next_fire_at, last_fired_at, watched, pending_since";

fn settings_json(w: &Workflow) -> AppResult<Value> {
    serde_json::to_value(&w.settings).map_err(|e| AppError::internal(e.to_string()))
}

impl PgUnitOfWork {
    async fn workflow_where(&mut self, sql_tail: &str, id: Uuid) -> AppResult<Option<Workflow>> {
        let sql = format!("SELECT {WORKFLOW_COLS} FROM workflows WHERE id = $1{sql_tail}");
        let row: Option<WorkflowRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(WorkflowRow::into_domain).transpose()
    }

    async fn schedule_where(&mut self, sql_tail: &str, id: Uuid) -> AppResult<Option<Schedule>> {
        let sql = format!(
            "SELECT {SCHEDULE_COLS} FROM workflow_schedules WHERE workflow_id = $1{sql_tail}"
        );
        let row: Option<ScheduleRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(ScheduleRow::into_domain).transpose()
    }
}

#[async_trait]
impl WorkflowRepository for PgUnitOfWork {
    async fn insert(&mut self, w: &Workflow) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO workflows (id, account_id, workspace_id, name, owner, run_as, settings, paused, created_at, created_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(w.id)
        .bind(self.tenant.account_id)
        .bind(w.workspace_id)
        .bind(&w.settings.name)
        .bind(&w.owner)
        .bind(&w.run_as)
        .bind(settings_json(w)?)
        .bind(w.paused)
        .bind(w.created_at)
        .bind(&w.created_by)
        .bind(w.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Workflow>> {
        self.workflow_where("", id).await
    }

    async fn lock(&mut self, id: Uuid) -> AppResult<Option<Workflow>> {
        self.workflow_where(" FOR UPDATE", id).await
    }

    async fn list(&mut self, after: Option<&WorkflowKey>, n: usize) -> AppResult<Vec<Workflow>> {
        let sql = format!(
            "SELECT {WORKFLOW_COLS} FROM workflows \
             WHERE ($1::text IS NULL OR (name, id) > ($1::text, $2::uuid)) \
             ORDER BY name, id LIMIT $3"
        );
        let rows: Vec<WorkflowRow> = sqlx::query_as(&sql)
            .bind(after.map(|k| k.name.clone()))
            .bind(after.map(|k| k.id))
            .bind(limit(n))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(WorkflowRow::into_domain).collect()
    }

    async fn update(&mut self, w: &Workflow) -> AppResult<()> {
        sqlx::query(
            "UPDATE workflows SET name = $2, run_as = $3, settings = $4, paused = $5, updated_at = $6 WHERE id = $1",
        )
        .bind(w.id)
        .bind(&w.settings.name)
        .bind(&w.run_as)
        .bind(settings_json(w)?)
        .bind(w.paused)
        .bind(w.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        // Task runs point at child runs of other workflows only by id (SET NULL).
        sqlx::query("DELETE FROM workflows WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, AclLevel)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, level FROM workflow_acl WHERE workflow_id = $1 ORDER BY principal, level",
        )
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(p, l)| Ok((p, AclLevel::parse(&l)?)))
            .collect()
    }

    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: AclLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO workflow_acl (account_id, workspace_id, workflow_id, principal, level, subject) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(id)
        .bind(principal)
        .bind(level.name())
        .bind(subject)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn acl_remove(
        &mut self,
        id: Uuid,
        principal: &str,
        level: AclLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM workflow_acl WHERE workflow_id = $1 AND principal = $2 AND level = $3 RETURNING subject",
        )
        .bind(id)
        .bind(principal)
        .bind(level.name())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(subject,)| StoredSubject(subject)))
    }

    async fn schedule(&mut self, id: Uuid) -> AppResult<Option<Schedule>> {
        self.schedule_where("", id).await
    }

    async fn lock_schedule(&mut self, id: Uuid) -> AppResult<Option<Schedule>> {
        self.schedule_where(" FOR UPDATE SKIP LOCKED", id).await
    }

    async fn save_schedule(&mut self, s: &Schedule) -> AppResult<()> {
        let watched =
            serde_json::to_value(&s.watched).map_err(|e| AppError::internal(e.to_string()))?;
        sqlx::query(
            "INSERT INTO workflow_schedules (workflow_id, account_id, workspace_id, kind, next_fire_at, last_fired_at, watched, pending_since) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (workflow_id) DO UPDATE SET kind = EXCLUDED.kind, next_fire_at = EXCLUDED.next_fire_at, \
             last_fired_at = EXCLUDED.last_fired_at, watched = EXCLUDED.watched, pending_since = EXCLUDED.pending_since",
        )
        .bind(s.workflow_id)
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(s.kind.as_str())
        .bind(s.next_fire_at)
        .bind(s.last_fired_at)
        .bind(watched)
        .bind(s.pending_since)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_schedule(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM workflow_schedules WHERE workflow_id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn insert_run(&mut self, r: &WorkflowRun) -> AppResult<()> {
        super::workflow_runs::insert_run(self, r).await
    }

    async fn run(&mut self, id: Uuid) -> AppResult<Option<WorkflowRun>> {
        super::workflow_runs::run(self, id, "").await
    }

    async fn lock_run(&mut self, id: Uuid, skip_locked: bool) -> AppResult<Option<WorkflowRun>> {
        let tail = if skip_locked {
            " FOR UPDATE SKIP LOCKED"
        } else {
            " FOR UPDATE"
        };
        super::workflow_runs::run(self, id, tail).await
    }

    async fn save_run(&mut self, r: &WorkflowRun) -> AppResult<()> {
        super::workflow_runs::save_run(self, r).await
    }

    async fn runs(&mut self, workflow: Uuid, q: &RunQuery) -> AppResult<Vec<WorkflowRun>> {
        super::workflow_runs::runs(self, workflow, q).await
    }

    async fn last_runs(&mut self, workflows: &[Uuid]) -> AppResult<Vec<WorkflowRun>> {
        super::workflow_runs::last_runs(self, workflows).await
    }

    async fn active_runs(&mut self, workflow: Uuid) -> AppResult<Vec<Uuid>> {
        let rows: Vec<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM workflow_runs WHERE workflow_id = $1 AND state IN ('queued', 'running') ORDER BY created_at",
        )
        .bind(workflow)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }
}
