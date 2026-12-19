//! HTTP surface (axum). Parses the request, calls QueryService, maps the
//! result. `ROUTES` is what the router serves; a test compares it with the
//! openapi operations marked `x-served-by: query_gateway`.

use super::cors::{self, CorsPolicy};
use super::http_statements::{
    self as statements, CANCEL, CREDENTIALS, PROFILE, STATEMENT, STATEMENTS,
};
use crate::application::credentials::CredentialService;
use crate::application::query::{
    DetailedError, QueryError, QueryRequest, QueryService, UNAVAILABLE_MESSAGE,
};
use crate::application::secrets::SecretService;
use crate::application::statements::StatementService;
use crate::domain::refusal::RefusedSecurable;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

/// (method, path) of every route, paths as served (openapi path under /api).
pub const ROUTES: &[(&str, &str)] = &[
    ("POST", "/api/1.0/lake/query"),
    ("POST", STATEMENTS),
    ("GET", STATEMENT),
    ("POST", CANCEL),
    ("GET", PROFILE),
    ("POST", CREDENTIALS),
    ("PUT", super::http_secrets::SECRETS),
    ("DELETE", super::http_secrets::SECRET),
    ("PUT", super::http_secrets::CONNECTION_SECRETS),
];

/// Every use case the gateway serves.
pub struct Services {
    pub query: Arc<QueryService>,
    pub statements: Arc<StatementService>,
    pub credentials: Arc<CredentialService>,
    pub secrets: Arc<SecretService>,
}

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
    /// The securables a refusal was about (G1); omitted when none is known.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<RefusedSecurable>,
}

/// The gateway's routes behind the CORS allowlist (`cors::apply`).
pub fn router(services: Services, cors: Arc<CorsPolicy>) -> Router {
    Router::new()
        .route(ROUTES[0].1, post(run_query))
        .with_state(services.query)
        .merge(statements::statements(services.statements))
        .merge(statements::credential(services.credentials))
        .merge(super::http_secrets::secrets(services.secrets))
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

pub(super) fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?.trim();
    (!token.is_empty()).then(|| token.to_string())
}

pub(super) fn error(e: QueryError) -> Response {
    detailed_error(e.into())
}

/// An error with the securables it was about (ErrorResponse.details).
pub(super) fn detailed_error(d: DetailedError) -> Response {
    let DetailedError { error: e, details } = d;
    let (status, error_code) = match &e {
        QueryError::Unauthenticated(_) => (StatusCode::UNAUTHORIZED, "UNAUTHENTICATED"),
        QueryError::PermissionDenied(_) => (StatusCode::FORBIDDEN, "PERMISSION_DENIED"),
        QueryError::Invalid(_) => (StatusCode::BAD_REQUEST, "INVALID_PARAMETER_VALUE"),
        QueryError::NotFound(_) => (StatusCode::NOT_FOUND, "NOT_FOUND"),
        QueryError::FailedPrecondition(_) => (StatusCode::BAD_REQUEST, "FAILED_PRECONDITION"),
        QueryError::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "TEMPORARILY_UNAVAILABLE"),
    };
    let message = if let QueryError::Unavailable(detail) = &e {
        tracing::warn!(%detail, "gateway call failed: dependency unavailable");
        UNAVAILABLE_MESSAGE.to_string()
    } else {
        e.to_string()
    };
    let body = ErrorBody {
        error_code,
        message,
        details,
    };
    (status, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_outage_is_temporarily_unavailable_without_detail() {
        let response = error(QueryError::Unavailable(
            "check timed out at 10.0.0.1".into(),
        ));
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error_code"], "TEMPORARILY_UNAVAILABLE");
        assert_eq!(body["message"], UNAVAILABLE_MESSAGE);
        assert!(body.get("details").is_none());
    }

    // G1: a refusal about a named securable says which, the message unchanged.
    #[tokio::test]
    async fn a_refusal_names_its_securable_in_details() {
        let response = detailed_error(DetailedError::no_select("main.sales.mv"));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error_code"], "PERMISSION_DENIED");
        assert_eq!(body["message"], crate::application::query::NO_SELECT);
        let expected = RefusedSecurable::select_on("main.sales.mv");
        assert_eq!(body["details"], serde_json::json!([expected]));
    }
}
