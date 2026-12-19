//! Our extensions under /api/1.0/lake: jobs here; workspaces and serving in
//! their own modules.

pub mod account;
pub mod ai;
pub mod ai_functions;
pub mod audit;
pub mod compute;
pub mod daily;
pub mod feature_serving;
pub mod oltp;
pub mod policies;
pub mod serving;
pub mod workflows;
pub mod workspaces;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::AppState;
use super::auth::Caller;
use super::error::UcError;
use super::uc::dto::{PermissionsList, UpdatePermissions};
use crate::application::jobs::{ListJobs, SubmitJob};
use crate::domain::JobView;
use lake_kernel::application::PageRequest;

#[derive(Deserialize)]
pub struct SubmitJobRequest {
    pub kind: String,
    pub max_attempts: Option<i32>,
    #[serde(default)]
    pub payload: Value,
    /// The compute to run on (phase 6); the workspace's default when absent.
    pub compute_id: Option<String>,
}

#[derive(Deserialize)]
pub struct ListJobsQuery {
    pub state: Option<String>,
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

#[derive(Serialize)]
pub struct JobPage {
    pub jobs: Vec<JobDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// The Job schema. The payload is the public one (JobPayload); a job's
/// catalog token never appears here, it rides the agent stream only.
#[derive(Serialize)]
pub struct JobDto {
    pub id: String,
    pub workspace_id: String,
    pub kind: &'static str,
    pub status: &'static str,
    pub owner: String,
    pub run_as: String,
    pub attempt: i32,
    pub max_attempts: i32,
    pub claimed_by: Option<String>,
    pub lease_expires_at: Option<i64>,
    pub error: Option<String>,
    pub result: Option<Value>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    pub payload: Value,
    pub caller_level: Option<&'static str>,
    /// A sql job's AI function counts (phase 14; openapi JobAiUsage).
    pub ai_usage: Option<crate::domain::job_ai::AiUsage>,
}

impl From<JobView> for JobDto {
    fn from(v: JobView) -> Self {
        let payload = v.payload();
        let caller_level = v.caller_level.map(|l| l.name());
        let j = v.job;
        JobDto {
            id: j.id.to_string(),
            workspace_id: j.workspace_id.to_string(),
            kind: j.kind.as_str(),
            status: j.status.as_str(),
            owner: j.owner,
            run_as: j.run_as,
            attempt: j.attempt,
            max_attempts: j.max_attempts,
            claimed_by: j.claimed_by,
            lease_expires_at: j.lease_expires_at.map(|t| t.timestamp_millis()),
            error: j.error,
            result: j.result,
            created_at: j.created_at.timestamp_millis(),
            finished_at: j.finished_at.map(|t| t.timestamp_millis()),
            payload,
            caller_level,
            ai_usage: j.ai_usage,
        }
    }
}

/// One page of the calling workspace's jobs the caller may view, newest first.
pub async fn list_jobs(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<ListJobsQuery>,
) -> Result<Json<JobPage>, UcError> {
    let req = ListJobs {
        state: q.state,
        page: PageRequest {
            max_results: q.max_results,
            page_token: q.page_token,
        },
    };
    let (views, next) = s.services.jobs.list(&p, req).await?;
    Ok(Json(JobPage {
        jobs: views.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

/// P-PLANE-01: the job is recorded and 202 returned; nothing runs inline.
pub async fn submit_job(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<SubmitJobRequest>,
) -> Result<(StatusCode, Json<JobDto>), UcError> {
    let req = SubmitJob {
        kind: b.kind,
        max_attempts: b.max_attempts,
        payload: b.payload,
    };
    let on = b.compute_id.as_deref().filter(|c| !c.is_empty());
    let job = s.services.jobs.submit_on(&p, req, on).await?;
    Ok((StatusCode::ACCEPTED, Json(job.into())))
}

pub async fn get_job(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<JobDto>, UcError> {
    Ok(Json(s.services.jobs.get(&p, &id).await?.into()))
}

pub async fn cancel_job(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<JobDto>, UcError> {
    Ok(Json(s.services.jobs.cancel(&p, &id).await?.into()))
}

pub async fn get_job_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<PermissionsList>, UcError> {
    Ok(Json(s.services.jobs.get_permissions(&p, &id).await?.into()))
}

pub async fn update_job_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdatePermissions>,
) -> Result<Json<PermissionsList>, UcError> {
    Ok(Json(
        s.services
            .jobs
            .update_permissions(&p, &id, b.into_changes())
            .await?
            .into(),
    ))
}
