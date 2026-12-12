//! Workflows (phase 7): definitions, ACL, pause, runs. Times are epoch ms.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::super::uc::dto::{PermissionsList, UpdatePermissions};
use crate::application::workflows::{ListRuns, WorkflowView};
use crate::domain::workflow::{
    Parameter, RawParameter, RawSettings, RawTask, RawTrigger, TaskRun, Trigger, WorkflowRun,
    WorkflowTask,
};
use lake_kernel::application::PageRequest;

#[derive(Deserialize)]
pub struct TaskBody {
    #[serde(default)]
    key: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    depends_on: Vec<String>,
    run_if: Option<String>,
    compute_id: Option<String>,
    sql: Option<String>,
    catalog: Option<String>,
    target_id: Option<String>,
    max_retries: Option<i64>,
    retry_delay_seconds: Option<i64>,
    timeout_seconds: Option<i64>,
}

#[derive(Deserialize)]
pub struct TriggerBody {
    #[serde(default)]
    kind: String,
    cron: Option<String>,
    timezone: Option<String>,
    #[serde(default)]
    tables: Vec<String>,
    min_interval_seconds: Option<i64>,
}

#[derive(Deserialize)]
pub struct ParameterBody {
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    ty: String,
    default: Option<String>,
}

/// The WorkflowSettings schema as received.
#[derive(Deserialize)]
pub struct SettingsBody {
    #[serde(default)]
    name: String,
    description: Option<String>,
    run_as: Option<String>,
    #[serde(default)]
    tasks: Vec<TaskBody>,
    trigger: Option<TriggerBody>,
    #[serde(default)]
    parameters: Vec<ParameterBody>,
    max_concurrent_runs: Option<i64>,
}

impl From<TaskBody> for RawTask {
    fn from(t: TaskBody) -> Self {
        RawTask {
            key: t.key,
            kind: t.kind,
            depends_on: t.depends_on,
            run_if: t.run_if,
            compute_id: t.compute_id,
            sql: t.sql,
            catalog: t.catalog,
            target_id: t.target_id,
            max_retries: t.max_retries,
            retry_delay_seconds: t.retry_delay_seconds,
            timeout_seconds: t.timeout_seconds,
        }
    }
}

impl From<SettingsBody> for RawSettings {
    fn from(b: SettingsBody) -> Self {
        RawSettings {
            name: b.name,
            description: b.description,
            run_as: b.run_as,
            tasks: b.tasks.into_iter().map(Into::into).collect(),
            trigger: b.trigger.map(|t| RawTrigger {
                kind: t.kind,
                cron: t.cron,
                timezone: t.timezone,
                tables: t.tables,
                min_interval_seconds: t.min_interval_seconds,
            }),
            parameters: b
                .parameters
                .into_iter()
                .map(|p| RawParameter {
                    name: p.name,
                    ty: p.ty,
                    default: p.default,
                })
                .collect(),
            max_concurrent_runs: b.max_concurrent_runs,
        }
    }
}

#[derive(Serialize)]
pub struct TaskRunDto {
    task_key: String,
    state: &'static str,
    attempt: i32,
    job_id: Option<String>,
    started_at: Option<i64>,
    ended_at: Option<i64>,
    error: Option<String>,
}

impl From<TaskRun> for TaskRunDto {
    fn from(t: TaskRun) -> Self {
        TaskRunDto {
            task_key: t.task_key,
            state: t.state.as_str(),
            attempt: t.attempt,
            job_id: t.job_id.map(|j| j.to_string()),
            started_at: t.started_at.map(|x| x.timestamp_millis()),
            ended_at: t.ended_at.map(|x| x.timestamp_millis()),
            error: t.error,
        }
    }
}

/// The WorkflowRun schema.
#[derive(Serialize)]
pub struct RunDto {
    run_id: String,
    workflow_id: String,
    state: &'static str,
    trigger: &'static str,
    attempt: i32,
    parameters: BTreeMap<String, String>,
    run_as: String,
    created_at: i64,
    started_at: Option<i64>,
    ended_at: Option<i64>,
    tasks: Vec<TaskRunDto>,
}

impl From<WorkflowRun> for RunDto {
    fn from(r: WorkflowRun) -> Self {
        RunDto {
            run_id: r.id.to_string(),
            workflow_id: r.workflow_id.to_string(),
            state: r.state.as_str(),
            trigger: r.trigger.as_str(),
            attempt: r.attempt,
            parameters: r.parameters,
            run_as: r.run_as,
            created_at: r.created_at.timestamp_millis(),
            started_at: r.started_at.map(|x| x.timestamp_millis()),
            ended_at: r.ended_at.map(|x| x.timestamp_millis()),
            tasks: r.tasks.into_iter().map(Into::into).collect(),
        }
    }
}

/// The Workflow schema: WorkflowSettings plus identity and state.
#[derive(Serialize)]
pub struct WorkflowDto {
    id: String,
    name: String,
    description: Option<String>,
    run_as: String,
    tasks: Vec<WorkflowTask>,
    trigger: Trigger,
    parameters: Vec<Parameter>,
    max_concurrent_runs: i64,
    owner: String,
    paused: bool,
    caller_level: Option<&'static str>,
    next_run_at: Option<i64>,
    created_at: i64,
    created_by: String,
}

impl From<WorkflowView> for WorkflowDto {
    fn from(v: WorkflowView) -> Self {
        let w = v.workflow;
        WorkflowDto {
            id: w.id.to_string(),
            name: w.settings.name,
            description: w.settings.description,
            run_as: w.run_as,
            tasks: w.settings.tasks,
            trigger: w.settings.trigger,
            parameters: w.settings.parameters,
            max_concurrent_runs: w.settings.max_concurrent_runs,
            owner: w.owner,
            paused: w.paused,
            caller_level: v.caller_level.map(|l| l.name()),
            next_run_at: v.next_run_at.map(|t| t.timestamp_millis()),
            created_at: w.created_at.timestamp_millis(),
            created_by: w.created_by,
        }
    }
}

/// The WorkflowSummary schema.
#[derive(Serialize)]
pub struct SummaryDto {
    id: String,
    name: String,
    owner: String,
    run_as: String,
    caller_level: Option<&'static str>,
    trigger_kind: &'static str,
    paused: bool,
    next_run_at: Option<i64>,
    last_run: Option<RunDto>,
}

impl From<WorkflowView> for SummaryDto {
    fn from(v: WorkflowView) -> Self {
        let w = v.workflow;
        SummaryDto {
            id: w.id.to_string(),
            trigger_kind: w.settings.trigger.kind.as_str(),
            name: w.settings.name,
            owner: w.owner,
            run_as: w.run_as,
            caller_level: v.caller_level.map(|l| l.name()),
            paused: w.paused,
            next_run_at: v.next_run_at.map(|t| t.timestamp_millis()),
            last_run: v.last_run.map(Into::into),
        }
    }
}

#[derive(Deserialize)]
pub struct PageQuery {
    max_results: Option<i64>,
    page_token: Option<String>,
}

#[derive(Deserialize)]
pub struct RunsQuery {
    state: Option<String>,
    max_results: Option<i64>,
    page_token: Option<String>,
}

#[derive(Serialize)]
pub struct WorkflowPage {
    workflows: Vec<SummaryDto>,
    next_page_token: Option<String>,
}

#[derive(Serialize)]
pub struct RunPage {
    runs: Vec<RunDto>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
pub struct PauseBody {
    paused: bool,
}

#[derive(Deserialize, Default)]
pub struct RunBody {
    #[serde(default)]
    parameters: BTreeMap<String, String>,
}

#[derive(Deserialize, Default)]
pub struct RepairBody {
    #[serde(default)]
    tasks: Vec<String>,
}

pub async fn list_workflows(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Result<Json<WorkflowPage>, UcError> {
    let page = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (views, next) = s.services.workflows.list(&p, page).await?;
    Ok(Json(WorkflowPage {
        workflows: views.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn create_workflow(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<SettingsBody>,
) -> Result<(StatusCode, Json<WorkflowDto>), UcError> {
    let view = s.services.workflows.create(&p, b.into()).await?;
    Ok((StatusCode::CREATED, Json(view.into())))
}

pub async fn get_workflow(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<WorkflowDto>, UcError> {
    Ok(Json(s.services.workflows.get(&p, &id).await?.into()))
}

pub async fn update_workflow(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<SettingsBody>,
) -> Result<Json<WorkflowDto>, UcError> {
    Ok(Json(
        s.services.workflows.update(&p, &id, b.into()).await?.into(),
    ))
}

pub async fn delete_workflow(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.workflows.delete(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_workflow_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<PermissionsList>, UcError> {
    Ok(Json(
        s.services.workflows.get_permissions(&p, &id).await?.into(),
    ))
}

pub async fn update_workflow_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdatePermissions>,
) -> Result<Json<PermissionsList>, UcError> {
    let changes = b.into_changes();
    Ok(Json(
        s.services
            .workflows
            .update_permissions(&p, &id, changes)
            .await?
            .into(),
    ))
}

pub async fn set_workflow_paused(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<PauseBody>,
) -> Result<Json<WorkflowDto>, UcError> {
    Ok(Json(
        s.services
            .workflows
            .set_paused(&p, &id, b.paused)
            .await?
            .into(),
    ))
}

pub async fn list_workflow_runs(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Query(q): Query<RunsQuery>,
) -> Result<Json<RunPage>, UcError> {
    let req = ListRuns {
        state: q.state,
        page: PageRequest {
            max_results: q.max_results,
            page_token: q.page_token,
        },
    };
    let (runs, next) = s.services.workflows.list_runs(&p, &id, req).await?;
    Ok(Json(RunPage {
        runs: runs.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

/// The body is optional (no parameter overrides).
pub async fn run_workflow(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    body: Option<Json<RunBody>>,
) -> Result<(StatusCode, Json<RunDto>), UcError> {
    let Json(b) = body.unwrap_or_default();
    let run = s.services.workflows.run(&p, &id, b.parameters).await?;
    Ok((StatusCode::CREATED, Json(run.into())))
}

pub async fn get_workflow_run(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((id, run_id)): Path<(String, String)>,
) -> Result<Json<RunDto>, UcError> {
    Ok(Json(
        s.services.workflows.get_run(&p, &id, &run_id).await?.into(),
    ))
}

pub async fn cancel_workflow_run(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((id, run_id)): Path<(String, String)>,
) -> Result<Json<RunDto>, UcError> {
    Ok(Json(
        s.services
            .workflows
            .cancel_run(&p, &id, &run_id)
            .await?
            .into(),
    ))
}

/// The body is optional (default: every failed or cancelled task).
pub async fn repair_workflow_run(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((id, run_id)): Path<(String, String)>,
    body: Option<Json<RepairBody>>,
) -> Result<Json<RunDto>, UcError> {
    let Json(b) = body.unwrap_or_default();
    let run = s
        .services
        .workflows
        .repair_run(&p, &id, &run_id, b.tasks)
        .await?;
    Ok(Json(run.into()))
}
