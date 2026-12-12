//! WorkflowRepository, run half: workflow_runs and workflow_task_runs
//! (migration 0011). A run is read with its task runs in declaration order.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::workflows::{corrupt, limit};
use super::{PgUnitOfWork, db_err};
use crate::domain::workflow::{
    ParentLink, RunState, TaskRun, TriggerKind, WorkflowRun, WorkflowSettings,
};
use crate::ports::workflows::RunQuery;
use lake_kernel::application::{AppError, AppResult};

const RUN_COLS: &str = "id, workflow_id, workspace_id, state, trigger, attempt, parameters, run_as, owner, \
     settings, parent_run_id, parent_task_key, depth, created_at, started_at, ended_at";

#[derive(sqlx::FromRow)]
struct RunRow {
    id: Uuid,
    workflow_id: Uuid,
    workspace_id: Uuid,
    state: String,
    trigger: String,
    attempt: i32,
    parameters: Value,
    run_as: String,
    owner: String,
    settings: Value,
    parent_run_id: Option<Uuid>,
    parent_task_key: Option<String>,
    depth: i32,
    created_at: DateTime<Utc>,
    started_at: Option<DateTime<Utc>>,
    ended_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    run_id: Uuid,
    task_key: String,
    state: String,
    attempt: i32,
    job_id: Option<Uuid>,
    child_run_id: Option<Uuid>,
    retry_at: Option<DateTime<Utc>>,
    started_at: Option<DateTime<Utc>>,
    ended_at: Option<DateTime<Utc>>,
    error: Option<String>,
}

impl TaskRow {
    fn into_domain(self) -> AppResult<TaskRun> {
        Ok(TaskRun {
            task_key: self.task_key,
            state: RunState::parse(&self.state).map_err(corrupt)?,
            attempt: self.attempt,
            job_id: self.job_id,
            child_run_id: self.child_run_id,
            retry_at: self.retry_at,
            started_at: self.started_at,
            ended_at: self.ended_at,
            error: self.error,
        })
    }
}

impl RunRow {
    fn into_domain(self, tasks: Vec<TaskRun>) -> AppResult<WorkflowRun> {
        let settings: WorkflowSettings = serde_json::from_value(self.settings).map_err(corrupt)?;
        let parameters: BTreeMap<String, String> =
            serde_json::from_value(self.parameters).map_err(corrupt)?;
        let parent = match (self.parent_run_id, self.parent_task_key) {
            (Some(run_id), Some(task_key)) => Some(ParentLink { run_id, task_key }),
            _ => None,
        };
        Ok(WorkflowRun {
            id: self.id,
            workflow_id: self.workflow_id,
            workspace_id: self.workspace_id,
            state: RunState::parse(&self.state).map_err(corrupt)?,
            trigger: TriggerKind::parse(&self.trigger).map_err(corrupt)?,
            attempt: self.attempt,
            parameters,
            run_as: self.run_as,
            owner: self.owner,
            settings,
            parent,
            depth: self.depth,
            created_at: self.created_at,
            started_at: self.started_at,
            ended_at: self.ended_at,
            tasks,
        })
    }
}

fn json(v: &impl serde::Serialize) -> AppResult<Value> {
    serde_json::to_value(v).map_err(|e| AppError::internal(e.to_string()))
}

/// Attach each run's task runs (declaration order).
async fn with_tasks(uow: &mut PgUnitOfWork, rows: Vec<RunRow>) -> AppResult<Vec<WorkflowRun>> {
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let tasks: Vec<TaskRow> = sqlx::query_as(
        "SELECT run_id, task_key, state, attempt, job_id, child_run_id, retry_at, started_at, ended_at, error \
         FROM workflow_task_runs WHERE run_id = ANY($1) ORDER BY run_id, position",
    )
    .bind(&ids)
    .fetch_all(&mut *uow.tx)
    .await
    .map_err(db_err)?;
    let mut by_run: BTreeMap<Uuid, Vec<TaskRun>> = BTreeMap::new();
    for t in tasks {
        by_run.entry(t.run_id).or_default().push(t.into_domain()?);
    }
    rows.into_iter()
        .map(|r| {
            let tasks = by_run.remove(&r.id).unwrap_or_default();
            r.into_domain(tasks)
        })
        .collect()
}

pub(super) async fn insert_run(uow: &mut PgUnitOfWork, r: &WorkflowRun) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO workflow_runs (id, account_id, workspace_id, workflow_id, state, trigger, attempt, parameters, \
         run_as, owner, settings, parent_run_id, parent_task_key, depth, created_at, started_at, ended_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(r.id)
    .bind(uow.tenant.account_id)
    .bind(r.workspace_id)
    .bind(r.workflow_id)
    .bind(r.state.as_str())
    .bind(r.trigger.as_str())
    .bind(r.attempt)
    .bind(json(&r.parameters)?)
    .bind(&r.run_as)
    .bind(&r.owner)
    .bind(json(&r.settings)?)
    .bind(r.parent.as_ref().map(|p| p.run_id))
    .bind(r.parent.as_ref().map(|p| p.task_key.clone()))
    .bind(r.depth)
    .bind(r.created_at)
    .bind(r.started_at)
    .bind(r.ended_at)
    .execute(&mut *uow.tx)
    .await
    .map_err(db_err)?;
    save_tasks(uow, r).await
}

async fn save_tasks(uow: &mut PgUnitOfWork, r: &WorkflowRun) -> AppResult<()> {
    for (position, t) in r.tasks.iter().enumerate() {
        sqlx::query(
            "INSERT INTO workflow_task_runs (run_id, task_key, account_id, workspace_id, position, state, attempt, \
             job_id, child_run_id, retry_at, started_at, ended_at, error) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
             ON CONFLICT (run_id, task_key) DO UPDATE SET state = EXCLUDED.state, attempt = EXCLUDED.attempt, \
             job_id = EXCLUDED.job_id, child_run_id = EXCLUDED.child_run_id, retry_at = EXCLUDED.retry_at, \
             started_at = EXCLUDED.started_at, ended_at = EXCLUDED.ended_at, error = EXCLUDED.error",
        )
        .bind(r.id)
        .bind(&t.task_key)
        .bind(uow.tenant.account_id)
        .bind(r.workspace_id)
        .bind(i32::try_from(position).unwrap_or(i32::MAX))
        .bind(t.state.as_str())
        .bind(t.attempt)
        .bind(t.job_id)
        .bind(t.child_run_id)
        .bind(t.retry_at)
        .bind(t.started_at)
        .bind(t.ended_at)
        .bind(&t.error)
        .execute(&mut *uow.tx)
        .await
        .map_err(db_err)?;
    }
    Ok(())
}

pub(super) async fn save_run(uow: &mut PgUnitOfWork, r: &WorkflowRun) -> AppResult<()> {
    sqlx::query(
        "UPDATE workflow_runs SET state = $2, attempt = $3, started_at = $4, ended_at = $5 WHERE id = $1",
    )
    .bind(r.id)
    .bind(r.state.as_str())
    .bind(r.attempt)
    .bind(r.started_at)
    .bind(r.ended_at)
    .execute(&mut *uow.tx)
    .await
    .map_err(db_err)?;
    save_tasks(uow, r).await
}

pub(super) async fn run(
    uow: &mut PgUnitOfWork,
    id: Uuid,
    lock: &str,
) -> AppResult<Option<WorkflowRun>> {
    let sql = format!("SELECT {RUN_COLS} FROM workflow_runs WHERE id = $1{lock}");
    let row: Option<RunRow> = sqlx::query_as(&sql)
        .bind(id)
        .fetch_optional(&mut *uow.tx)
        .await
        .map_err(db_err)?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(with_tasks(uow, vec![row]).await?.pop())
}

pub(super) async fn runs(
    uow: &mut PgUnitOfWork,
    workflow: Uuid,
    q: &RunQuery,
) -> AppResult<Vec<WorkflowRun>> {
    let sql = format!(
        "SELECT {RUN_COLS} FROM workflow_runs WHERE workflow_id = $1 \
         AND ($2::text IS NULL OR state = $2) \
         AND ($3::timestamptz IS NULL OR (created_at, id) < ($3::timestamptz, $4::uuid)) \
         ORDER BY created_at DESC, id DESC LIMIT $5"
    );
    let rows: Vec<RunRow> = sqlx::query_as(&sql)
        .bind(workflow)
        .bind(q.state.map(RunState::as_str))
        .bind(q.after.map(|k| k.created_at))
        .bind(q.after.map(|k| k.id))
        .bind(limit(q.limit))
        .fetch_all(&mut *uow.tx)
        .await
        .map_err(db_err)?;
    with_tasks(uow, rows).await
}

pub(super) async fn last_runs(
    uow: &mut PgUnitOfWork,
    workflows: &[Uuid],
) -> AppResult<Vec<WorkflowRun>> {
    if workflows.is_empty() {
        return Ok(vec![]);
    }
    let sql = format!(
        "SELECT DISTINCT ON (workflow_id) {RUN_COLS} FROM workflow_runs WHERE workflow_id = ANY($1) \
         ORDER BY workflow_id, created_at DESC, id DESC"
    );
    let rows: Vec<RunRow> = sqlx::query_as(&sql)
        .bind(workflows)
        .fetch_all(&mut *uow.tx)
        .await
        .map_err(db_err)?;
    with_tasks(uow, rows).await
}
