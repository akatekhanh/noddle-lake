//! The query gateway's channel for metric views (phase 15, P15a), next to
//! `gateway`: not an openapi operation; every call carries the gateway's
//! service token and the caller's data token.
//!
//! - `POST metric-views {tables}`: which of a warehouse statement's tables
//!   (`catalog.schema.table`) are metric views, each with whether the
//!   token's principal may SELECT it (resolvePolicies' rule: workspace
//!   member, SELECT on the entry) and - only then - its parsed definition
//!   (M1), so the gateway expands the statement over the view's sources.
//!   Names that are no metric view are left out.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::AppState;
use super::error::UcError;
use super::gateway::caller;
use lake_catalog::application::policies::MAX_RESOLVE_TABLES;
use lake_catalog::domain::metric_view::MetricViewSpec;
use lake_kernel::application::AppError;

const BASE: &str = "/internal/gateway/v1";

pub fn routes() -> Router<AppState> {
    Router::new().route(&format!("{BASE}/metric-views"), post(metric_views))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TablesRequest {
    pub tables: Vec<String>,
}

#[derive(Serialize)]
pub struct MetricViewDto {
    pub full_name: String,
    pub table_id: Uuid,
    pub select: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec: Option<MetricViewSpec>,
}

#[derive(Serialize)]
pub struct MetricViewsDto {
    pub metric_views: Vec<MetricViewDto>,
}

async fn metric_views(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<TablesRequest>,
) -> Result<Json<MetricViewsDto>, UcError> {
    let c = caller(&s, &headers).await?;
    if b.tables.len() > MAX_RESOLVE_TABLES {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: a statement names at most {MAX_RESOLVE_TABLES} tables"
        ))
        .into());
    }
    let found = s
        .services
        .metric_views
        .for_statement(c.tenant, &b.tables)
        .await?;
    if found.is_empty() {
        return Ok(Json(MetricViewsDto {
            metric_views: vec![],
        }));
    }
    let ids: Vec<String> = found.iter().map(|v| v.table_id.to_string()).collect();
    let resolved = s
        .services
        .policies
        .resolve(c.tenant, c.principal_id, &ids)
        .await?;
    let metric_views = found
        .into_iter()
        .zip(resolved)
        .map(|(v, r)| {
            let select = r.select && r.table_id == v.table_id;
            MetricViewDto {
                full_name: v.full_name,
                table_id: v.table_id,
                select,
                spec: select.then_some(v.definition.spec),
            }
        })
        .collect();
    Ok(Json(MetricViewsDto { metric_views }))
}
