//! Our extensions under /api/1.0/lake: jobs here; workspaces and serving in
//! their own modules.

pub mod oltp;
pub mod policies;
pub mod serving;
pub mod workspaces;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::AppState;
use super::auth::Caller;
use super::error::UcError;
use super::uc::dto::{PermissionsList, UpdatePermissions};
use crate::application::jobs::SubmitJob;
use crate::domain::Job;

#[derive(Deserialize)]
pub struct SubmitJobRequest {
    pub kind: String,
    pub max_attempts: Option<i32>,
    #[serde(default)]
    pub payload: Value,
}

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
}

impl From<Job> for JobDto {
    fn from(j: Job) -> Self {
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
        }
    }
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
    let job = s.services.jobs.submit(&p, req).await?;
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
