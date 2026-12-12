//! The AI gateway's channel (`/internal/ai/v1`, phase 10). Like the query
//! gateway's (`gateway.rs`): not an openapi operation, every call carries
//! the gateway's service token and the caller's data token as the bearer,
//! and acts for the token's principal only.
//!
//! - `POST endpoint-session {name}`: the endpoint's configuration and its
//!   connections' ids and base URLs (CAN_QUERY re-checked).
//! - `POST index-session {name}`: the index table, its columns and a
//!   short-lived catalog token (SELECT re-checked).
//! - `POST usage {endpoint, request_id, ...}`: one call's M1 counts.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::AppState;
use super::error::UcError;
use super::gateway::caller;
use crate::domain::ai::{ServingConfig, UsageEvent};

const BASE: &str = "/internal/ai/v1";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(&format!("{BASE}/endpoint-session"), post(endpoint_session))
        .route(&format!("{BASE}/index-session"), post(index_session))
        .route(&format!("{BASE}/usage"), post(usage))
}

#[derive(Deserialize)]
pub struct NameRequest {
    pub name: String,
}

#[derive(Serialize)]
pub struct ConnectionDto {
    pub id: Uuid,
    pub name: String,
    pub base_url: Option<String>,
}

#[derive(Serialize)]
pub struct EndpointSessionDto {
    pub principal: String,
    pub endpoint_id: Uuid,
    pub name: String,
    pub config: ServingConfig,
    pub connections: Vec<ConnectionDto>,
}

async fn endpoint_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<NameRequest>,
) -> Result<Json<EndpointSessionDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let e = s.services.ai.endpoint_session(c, &b.name).await?;
    Ok(Json(EndpointSessionDto {
        principal: e.principal,
        endpoint_id: e.endpoint_id,
        name: e.name,
        config: e.config,
        connections: e
            .connections
            .into_iter()
            .map(|c| ConnectionDto {
                id: c.id,
                name: c.name,
                base_url: c.base_url,
            })
            .collect(),
    }))
}

#[derive(Serialize)]
pub struct IndexSessionDto {
    pub principal: String,
    pub index_id: Uuid,
    pub table_id: Uuid,
    pub table: String,
    pub catalog: String,
    pub primary_key: String,
    pub text_column: Option<String>,
    pub embedding_endpoint: Option<String>,
    pub embedding_dimension: Option<u32>,
    pub catalog_token: String,
}

async fn index_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<NameRequest>,
) -> Result<Json<IndexSessionDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let i = s.services.ai.index_session(c, &b.name).await?;
    Ok(Json(IndexSessionDto {
        principal: i.principal,
        index_id: i.index_id,
        table_id: i.table_id,
        table: i.table,
        catalog: i.catalog,
        primary_key: i.primary_key,
        text_column: i.text_column,
        embedding_endpoint: i.embedding_endpoint,
        embedding_dimension: i.embedding_dimension,
        catalog_token: i.catalog_token,
    }))
}

/// One call's usage (the AI gateway's UsageReport).
#[derive(Deserialize)]
pub struct UsageRequest {
    pub endpoint: String,
    pub request_id: Uuid,
    pub served_entity: Option<String>,
    /// Epoch milliseconds.
    pub at: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub latency_ms: i64,
    pub status: String,
}

async fn usage(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<UsageRequest>,
) -> Result<StatusCode, UcError> {
    let c = caller(&s, &headers).await?;
    let at = DateTime::<Utc>::from_timestamp_millis(b.at).unwrap_or_else(Utc::now);
    let event = UsageEvent {
        request_id: b.request_id,
        endpoint_id: Uuid::nil(),
        principal: String::new(),
        served_entity: b.served_entity,
        at,
        input_tokens: b.input_tokens,
        output_tokens: b.output_tokens,
        latency_ms: b.latency_ms,
        status: b.status,
    };
    s.services.ai.record_usage(c, &b.endpoint, event).await?;
    Ok(StatusCode::NO_CONTENT)
}
