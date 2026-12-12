//! HTTP for secret values (openapi putSecret, deleteSecret,
//! putConnectionSecrets): the browser sends a value straight to its
//! workspace's data plane with a data token.
//! A value is never logged, echoed or put in an error; a malformed body
//! gets a fixed message (a JSON error could quote the input).

use super::http::{bearer, error};
use crate::application::query::QueryError;
use crate::application::secrets::SecretService;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, put};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const SECRETS: &str = "/api/1.0/lake/secret-scopes/{id}/secrets";
pub const SECRET: &str = "/api/1.0/lake/secret-scopes/{id}/secrets/{key}";
pub const CONNECTION_SECRETS: &str = "/api/1.0/lake/connections/{name}/secret-options";

/// putSecret request body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutBody {
    key: String,
    value: String,
}

/// putConnectionSecrets request body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionsBody {
    options: BTreeMap<String, String>,
}

fn token(headers: &HeaderMap) -> Result<String, Response> {
    bearer(headers).ok_or_else(|| {
        error(QueryError::Unauthenticated(
            "a data token is required".into(),
        ))
    })
}

async fn put_secret(
    State(service): State<Arc<SecretService>>,
    headers: HeaderMap,
    Path(scope): Path<String>,
    body: Bytes,
) -> Response {
    let token = match token(&headers) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let Ok(body) = serde_json::from_slice::<PutBody>(&body) else {
        return error(QueryError::Invalid(
            "INVALID_PARAMETER_VALUE: body must be JSON {\"key\": string, \"value\": string}"
                .into(),
        ));
    };
    match service.put(&token, &scope, &body.key, &body.value).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(e),
    }
}

async fn delete_secret(
    State(service): State<Arc<SecretService>>,
    headers: HeaderMap,
    Path((scope, key)): Path<(String, String)>,
) -> Response {
    let token = match token(&headers) {
        Ok(t) => t,
        Err(r) => return r,
    };
    match service.delete(&token, &scope, &key).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(e),
    }
}

async fn put_connection_secrets(
    State(service): State<Arc<SecretService>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    body: Bytes,
) -> Response {
    let token = match token(&headers) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let Ok(body) = serde_json::from_slice::<OptionsBody>(&body) else {
        return error(QueryError::Invalid(
            "INVALID_PARAMETER_VALUE: body must be JSON {\"options\": {string: string}}".into(),
        ));
    };
    match service.put_connection(&token, &name, &body.options).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(e),
    }
}

/// The secret routes.
pub fn secrets(service: Arc<SecretService>) -> Router {
    Router::new()
        .route(SECRETS, put(put_secret))
        .route(SECRET, delete(delete_secret))
        .route(CONNECTION_SECRETS, put(put_connection_secrets))
        .with_state(service)
}
