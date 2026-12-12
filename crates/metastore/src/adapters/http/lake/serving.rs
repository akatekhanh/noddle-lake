//! /api/1.0/lake serving control: marts and data tokens.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::super::uc::dto::PageQuery;
use crate::application::serving::CreateMart;
use crate::domain::Mart;
use lake_kernel::application::PageRequest;

#[derive(Deserialize)]
pub struct CreateMartRequest {
    pub name: String,
    pub source_table: String,
}

#[derive(Serialize)]
pub struct MartDto {
    pub id: String,
    pub name: String,
    pub workspace_id: String,
    pub source_table: String,
    pub source_table_id: String,
    pub target_database: String,
    pub target_table: String,
    pub snapshot_id: i64,
    pub served_snapshot_id: Option<i64>,
    pub last_job_id: String,
    pub created_by: String,
    pub created_at: i64,
    pub refreshed_at: Option<i64>,
}

impl From<Mart> for MartDto {
    fn from(m: Mart) -> Self {
        MartDto {
            id: m.id.to_string(),
            target_database: Mart::target_database(m.workspace_id),
            target_table: m.name.clone(),
            name: m.name,
            workspace_id: m.workspace_id.to_string(),
            source_table: m.source_table,
            source_table_id: m.source_table_id.to_string(),
            snapshot_id: m.snapshot_id,
            served_snapshot_id: m.served_snapshot_id,
            last_job_id: m.last_job_id.to_string(),
            created_by: m.created_by,
            created_at: m.created_at.timestamp_millis(),
            refreshed_at: m.refreshed_at.map(|t| t.timestamp_millis()),
        }
    }
}

#[derive(Serialize)]
pub struct ListMartsResponse {
    pub marts: Vec<MartDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct CreateDataTokenRequest {
    pub ttl_seconds: Option<i64>,
}

#[derive(Serialize)]
pub struct DataTokenDto {
    pub token: String,
    pub expires_at: i64,
    pub gateway_url: String,
    pub ai_gateway_url: Option<String>,
}

/// 202: the mart is recorded and its first copy is queued (P-PLANE-01).
pub async fn create_mart(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateMartRequest>,
) -> Result<(StatusCode, Json<MartDto>), UcError> {
    let req = CreateMart {
        name: b.name,
        source_table: b.source_table,
    };
    let mart = s.services.serving.create_mart(&p, req).await?;
    Ok((StatusCode::ACCEPTED, Json(mart.into())))
}

pub async fn list_marts(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListMartsResponse>, UcError> {
    let page = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (items, next) = s.services.serving.list_marts(&p, page).await?;
    Ok(Json(ListMartsResponse {
        marts: items.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn refresh_mart(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<MartDto>), UcError> {
    let mart = s.services.serving.refresh_mart(&p, &id).await?;
    Ok((StatusCode::ACCEPTED, Json(mart.into())))
}

pub async fn create_data_token(
    State(s): State<AppState>,
    Caller(p): Caller,
    body: Option<Json<CreateDataTokenRequest>>,
) -> Result<Json<DataTokenDto>, UcError> {
    let ttl = body.and_then(|Json(b)| b.ttl_seconds);
    let t = s.services.serving.create_data_token(&p, ttl).await?;
    Ok(Json(DataTokenDto {
        token: t.token,
        expires_at: t.expires_at.timestamp_millis(),
        gateway_url: t.gateway_url,
        ai_gateway_url: t.ai_gateway_url,
    }))
}
