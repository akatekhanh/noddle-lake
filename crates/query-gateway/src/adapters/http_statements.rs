//! HTTP for warehouse statements and database credentials (openapi
//! executeStatement, getStatement, cancelStatement, getStatementProfile,
//! generateDatabaseCredential). Errors use the serving route's mapping.

use super::http::{bearer, detailed_error, error};
use crate::application::credentials::CredentialService;
use crate::application::query::QueryError;
use crate::application::statements::{ExecuteRequest, StatementService};
use crate::domain::profile::Operator;
use crate::domain::statement::Parameter;
use crate::domain::statements::{Failure, StatementRecord};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use uuid::Uuid;

pub const STATEMENTS: &str = "/api/1.0/lake/statements";
pub const STATEMENT: &str = "/api/1.0/lake/statements/{statement_id}";
pub const CANCEL: &str = "/api/1.0/lake/statements/{statement_id}/cancel";
pub const PROFILE: &str = "/api/1.0/lake/statements/{statement_id}/profile";
pub const CREDENTIALS: &str = "/api/1.0/lake/database-instances/{name}/credentials";

#[derive(Debug, Deserialize)]
pub struct ParameterBody {
    pub name: String,
    pub value: Option<String>,
    #[serde(rename = "type")]
    pub sql_type: Option<String>,
}

/// executeStatement request body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecuteBody {
    pub warehouse_id: Uuid,
    pub statement: String,
    pub catalog: Option<String>,
    pub schema: Option<String>,
    #[serde(default)]
    pub parameters: Vec<ParameterBody>,
    pub row_limit: Option<u32>,
    pub wait_seconds: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct ColumnDto {
    pub name: String,
    #[serde(rename = "type")]
    pub column_type: String,
}

/// openapi Statement.
#[derive(Debug, Serialize)]
pub struct StatementDto {
    pub statement_id: Uuid,
    pub warehouse_id: Uuid,
    pub status: &'static str,
    pub error: Option<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<ColumnDto>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    pub duration_ms: Option<i64>,
    pub bytes_read: Option<i64>,
    pub tables: Vec<String>,
}

impl From<StatementRecord> for StatementDto {
    fn from(r: StatementRecord) -> Self {
        let duration_ms = r.duration_ms();
        let (columns, rows, truncated) = match r.result {
            Some(result) => {
                let columns = result
                    .columns
                    .into_iter()
                    .map(|(name, column_type)| ColumnDto { name, column_type })
                    .collect();
                (Some(columns), Some(result.rows), Some(result.truncated))
            }
            None => (None, None, None),
        };
        Self {
            statement_id: r.id,
            warehouse_id: r.origin.warehouse_id,
            status: r.status.as_str(),
            error: r.error,
            columns,
            rows,
            row_count: r.row_count,
            truncated,
            duration_ms,
            bytes_read: r.bytes_read,
            tables: r.tables,
        }
    }
}

/// openapi StatementProfile.
#[derive(Debug, Serialize)]
pub struct ProfileDto {
    pub statement_id: Uuid,
    pub statement: String,
    pub operators: Vec<Operator>,
}

#[derive(Debug, Serialize)]
pub struct CredentialDto {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
    pub expires_at: i64,
}

fn token(headers: &HeaderMap) -> Result<String, Response> {
    bearer(headers).ok_or_else(|| {
        error(QueryError::Unauthenticated(
            "a data token is required".into(),
        ))
    })
}

fn statement_id(raw: &str) -> Result<Uuid, Response> {
    Uuid::parse_str(raw).map_err(|_| {
        error(QueryError::Invalid(
            "INVALID_PARAMETER_VALUE: statement_id must be a UUID".into(),
        ))
    })
}

fn reply(result: Result<StatementRecord, QueryError>) -> Response {
    match result {
        Ok(record) => Json(StatementDto::from(record)).into_response(),
        Err(e) => error(e),
    }
}

async fn execute(
    State(service): State<Arc<StatementService>>,
    headers: HeaderMap,
    body: Result<Json<ExecuteBody>, JsonRejection>,
) -> Response {
    let token = match token(&headers) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let Ok(Json(body)) = body else {
        return error(QueryError::Invalid(
            "INVALID_PARAMETER_VALUE: body must be JSON {\"warehouse_id\": uuid, \"statement\": string, ...}".into(),
        ));
    };
    let request = ExecuteRequest {
        token,
        warehouse_id: body.warehouse_id,
        statement: body.statement,
        catalog: body.catalog,
        schema: body.schema,
        parameters: body
            .parameters
            .into_iter()
            .map(|p| Parameter {
                name: p.name,
                value: p.value,
                sql_type: p.sql_type,
            })
            .collect(),
        row_limit: body.row_limit,
        wait_seconds: body.wait_seconds,
    };
    match service.execute_detailed(request).await {
        Ok(record) => Json(StatementDto::from(record)).into_response(),
        Err(e) => detailed_error(e),
    }
}

async fn get_statement(
    State(service): State<Arc<StatementService>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    match (token(&headers), statement_id(&id)) {
        (Ok(token), Ok(id)) => reply(service.get(&token, id).await),
        (Err(r), _) | (_, Err(r)) => r,
    }
}

async fn cancel_statement(
    State(service): State<Arc<StatementService>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    match (token(&headers), statement_id(&id)) {
        (Ok(token), Ok(id)) => reply(service.cancel(&token, id).await),
        (Err(r), _) | (_, Err(r)) => r,
    }
}

async fn statement_profile(
    State(service): State<Arc<StatementService>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (token, id) = match (token(&headers), statement_id(&id)) {
        (Ok(token), Ok(id)) => (token, id),
        (Err(r), _) | (_, Err(r)) => return r,
    };
    match service.profile(&token, id).await {
        Ok(p) => Json(ProfileDto {
            statement_id: p.statement_id,
            statement: p.statement,
            operators: p.operators,
        })
        .into_response(),
        Err(e) => error(e),
    }
}

async fn credentials(
    State(service): State<Arc<CredentialService>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Response {
    let token = match token(&headers) {
        Ok(t) => t,
        Err(r) => return r,
    };
    match service.issue(&token, &name).await {
        Ok(c) => Json(CredentialDto {
            host: c.host,
            port: c.port,
            database: c.database,
            username: c.username,
            password: c.password,
            expires_at: c.expires_at,
        })
        .into_response(),
        Err(e) => error(e),
    }
}

/// The statement routes.
pub fn statements(service: Arc<StatementService>) -> Router {
    Router::new()
        .route(STATEMENTS, post(execute))
        .route(STATEMENT, get(get_statement))
        .route(CANCEL, post(cancel_statement))
        .route(PROFILE, get(statement_profile))
        .with_state(service)
}

/// The credential route.
pub fn credential(service: Arc<CredentialService>) -> Router {
    Router::new()
        .route(CREDENTIALS, post(credentials))
        .with_state(service)
}
