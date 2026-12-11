//! HTTP surface (axum). Parses the request, calls QueryService, maps the
//! result. `ROUTES` is what the router serves; a test compares it with the
//! openapi operations marked `x-served-by: query_gateway`.

use super::cors::{self, CorsPolicy};
use crate::application::query::{QueryError, QueryRequest, QueryService};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

/// (method, path) of every route, paths as served (openapi path under /api).
pub const ROUTES: &[(&str, &str)] = &[("POST", "/api/1.0/lake/query")];

/// runServingQuery request body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryBody {
    pub sql: String,
    /// 1..=10000, default 1000.
    pub max_rows: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct ColumnDto {
    pub name: String,
    #[serde(rename = "type")]
    pub column_type: String,
}

/// runServingQuery 200 body.
#[derive(Debug, Serialize)]
pub struct QueryResponse {
    pub columns: Vec<ColumnDto>,
    pub rows: Vec<Vec<Value>>,
    pub row_count: usize,
    pub truncated: bool,
}

/// UC-style ErrorResponse.
#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub error_code: &'static str,
    pub message: String,
}

/// The gateway's routes behind the CORS allowlist (`cors::apply`).
pub fn router(service: Arc<QueryService>, cors: Arc<CorsPolicy>) -> Router {
    Router::new()
        .route(ROUTES[0].1, post(run_query))
        .with_state(service)
        .layer(axum::middleware::from_fn_with_state(cors, cors::apply))
}

async fn run_query(
    State(service): State<Arc<QueryService>>,
    headers: HeaderMap,
    body: Result<Json<QueryBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Some(token) = bearer(&headers) else {
        return error(QueryError::Unauthenticated(
            "a data token is required".into(),
        ));
    };
    let Ok(Json(body)) = body else {
        return error(QueryError::Invalid(
            "body must be JSON {\"sql\": string, \"max_rows\"?: integer}".into(),
        ));
    };
    let request = QueryRequest {
        token,
        sql: body.sql,
        max_rows: body.max_rows,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    match service.run(&request, now).await {
        Ok(result) => {
            let columns = result
                .columns
                .into_iter()
                .map(|(name, column_type)| ColumnDto { name, column_type })
                .collect();
            let response = QueryResponse {
                row_count: result.rows.len(),
                columns,
                rows: result.rows,
                truncated: result.truncated,
            };
            Json(response).into_response()
        }
        Err(e) => error(e),
    }
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?.trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn error(e: QueryError) -> Response {
    let (status, error_code) = match &e {
        QueryError::Unauthenticated(_) => (StatusCode::UNAUTHORIZED, "UNAUTHENTICATED"),
        QueryError::PermissionDenied(_) => (StatusCode::FORBIDDEN, "PERMISSION_DENIED"),
        QueryError::Invalid(_) => (StatusCode::BAD_REQUEST, "INVALID_PARAMETER_VALUE"),
        QueryError::NotFound(_) => (StatusCode::NOT_FOUND, "NOT_FOUND"),
        QueryError::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "INTERNAL_ERROR"),
    };
    if status == StatusCode::SERVICE_UNAVAILABLE {
        tracing::warn!("serving query failed: {e}");
    }
    let body = ErrorBody {
        error_code,
        message: e.to_string(),
    };
    (status, Json(body)).into_response()
}
