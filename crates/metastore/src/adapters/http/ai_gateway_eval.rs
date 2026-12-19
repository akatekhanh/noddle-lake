//! The AI gateway's channel, phase 17 (P17a): not openapi operations, like
//! the rest of `/internal/ai/v1` (`ai_gateway.rs`) - the gateway's service
//! token plus the caller's data token, acting for the token's principal.
//!
//! - `POST review-session {name, create}`: the endpoint's assessments table
//!   (created on the first label when `create`), a token for the endpoint's
//!   creator to write it (create only) and one for the caller to read it.
//! - `POST dataset-session {table}`: a registered evaluation dataset's table,
//!   the evaluation columns it has and a token for the caller, after MODIFY.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::AppState;
use super::error::UcError;
use super::gateway::caller;

const BASE: &str = "/internal/ai/v1";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(&format!("{BASE}/review-session"), post(review_session))
        .route(&format!("{BASE}/dataset-session"), post(dataset_session))
}

#[derive(Deserialize)]
pub struct ReviewRequest {
    pub name: String,
    #[serde(default)]
    pub create: bool,
}

#[derive(Serialize)]
pub struct ReviewSessionDto {
    pub principal: String,
    pub endpoint_id: Uuid,
    pub endpoint: String,
    pub assessments_table: Option<String>,
    pub assessments_table_id: Option<Uuid>,
    pub writer_token: Option<String>,
    pub reader_token: String,
}

async fn review_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<ReviewRequest>,
) -> Result<Json<ReviewSessionDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let r = s.services.ai.review_session(c, &b.name, b.create).await?;
    Ok(Json(ReviewSessionDto {
        principal: r.principal,
        endpoint_id: r.endpoint_id,
        endpoint: r.endpoint,
        assessments_table: r.assessments_table,
        assessments_table_id: r.assessments_table_id,
        writer_token: r.writer_token,
        reader_token: r.reader_token,
    }))
}

#[derive(Deserialize)]
pub struct DatasetRequest {
    pub table: String,
}

#[derive(Serialize)]
pub struct DatasetSessionDto {
    pub principal: String,
    pub table: String,
    pub table_id: Uuid,
    pub columns: Vec<String>,
    pub catalog_token: String,
}

async fn dataset_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<DatasetRequest>,
) -> Result<Json<DatasetSessionDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let d = s.services.ai.dataset_session(c, &b.table).await?;
    Ok(Json(DatasetSessionDto {
        principal: d.principal,
        table: d.table,
        table_id: d.table_id,
        columns: d.columns,
        catalog_token: d.catalog_token,
    }))
}
