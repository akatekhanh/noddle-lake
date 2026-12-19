//! The query gateway's channel (`/internal/gateway/v1`, phase 8). Not an
//! openapi operation and not reachable with a platform token: every call
//! carries the gateway's service token (`X-Lake-Gateway-Token`, signed with
//! the data-token key); session calls also carry the caller's data token as
//! the bearer and act for its principal only.
//!
//! - `POST warehouse-session {warehouse_id, statement_id}`: the warehouse,
//!   started when stopped, and a short-lived catalog token for the caller.
//! - `POST database-session {name}`: the database instance behind a name.
//! - `POST query-history {entries}`: M1 history entries (no text, no rows).
//! - `POST secret-key {scope_id, key, updated_at}`: a secret the data plane
//!   stored (`updated_at` epoch ms) or deleted (null), for listSecrets; the
//!   value never comes here (workspace_objects secret_scope).
//! - `POST connection-secret-options {name, keys, updated_at}`:
//!   putConnectionSecrets' control-plane half - the connection's id after
//!   MANAGE; the option names are recorded, the values never come here.
//! - `POST deleted-secrets {after, account_id}` (service token only): the
//!   tombstones of deleted scopes and connections after `after`, so the
//!   data plane removes their values.
//! - `POST ai-functions {}`: the AI function defaults of the data token's
//!   workspace (`{chat_endpoint, embedding_endpoint, task_endpoints}`,
//!   endpoint names only; business-spec ai.ai_functions).

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::AppState;
use super::error::UcError;
use crate::application::gateway::TokenCaller;
use crate::application::tenancy::require_active;
use crate::domain::insights::QueryHistoryEntry;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

/// Header that carries the gateway's service token.
pub const SERVICE_HEADER: &str = "x-lake-gateway-token";
const BASE: &str = "/internal/gateway/v1";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            &format!("{BASE}/warehouse-session"),
            post(warehouse_session),
        )
        .route(&format!("{BASE}/database-session"), post(database_session))
        .route(&format!("{BASE}/query-history"), post(query_history))
        .route(&format!("{BASE}/secret-key"), post(secret_key))
        .route(
            &format!("{BASE}/connection-secret-options"),
            post(connection_secret_options),
        )
        .route(&format!("{BASE}/deleted-secrets"), post(deleted_secrets))
        .route(&format!("{BASE}/ai-functions"), post(ai_functions))
}

pub(super) fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// The gateway's service token must be valid.
pub(super) fn gateway(s: &AppState, headers: &HeaderMap) -> AppResult<()> {
    let token = text(headers, SERVICE_HEADER).ok_or_else(|| {
        AppError::Unauthenticated("the gateway's service token is required".into())
    })?;
    s.tokens.verify_gateway(token, chrono::Utc::now())
}

/// The data token's principal and tenant, in an account this process serves.
pub(super) async fn caller(s: &AppState, headers: &HeaderMap) -> AppResult<TokenCaller> {
    gateway(s, headers)?;
    let token = text(headers, header::AUTHORIZATION.as_str())
        .and_then(|h| h.strip_prefix("Bearer "))
        .map(str::trim)
        .ok_or_else(|| AppError::Unauthenticated("a data token is required".into()))?;
    let claims = s.tokens.verify_data(token, chrono::Utc::now())?;
    let account_id = claims
        .acc
        .unwrap_or_else(|| s.services.tenancy.bootstrap().account_id);
    let account = s.services.tenancy.served(account_id).await?;
    require_active(&account)?;
    Ok(TokenCaller {
        tenant: Tenant {
            account_id,
            workspace_id: claims.ws,
        },
        principal_id: claims.sub,
        expires_at: claims.exp,
    })
}

#[derive(Deserialize)]
pub struct WarehouseRequest {
    pub warehouse_id: Uuid,
    pub statement_id: Uuid,
}

#[derive(Serialize)]
pub struct WarehouseDto {
    pub id: Uuid,
    pub name: String,
    pub kind: &'static str,
    pub engine: &'static str,
    pub state: &'static str,
    pub threads: Option<u32>,
    pub memory_gb: Option<u32>,
}

#[derive(Serialize)]
pub struct WarehouseSessionDto {
    pub principal: String,
    pub warehouse: WarehouseDto,
    pub catalog_token: String,
}

async fn warehouse_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<WarehouseRequest>,
) -> Result<Json<WarehouseSessionDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let session = s
        .services
        .gateway
        .warehouse_session(c, b.warehouse_id, b.statement_id)
        .await?;
    let w = session.warehouse;
    Ok(Json(WarehouseSessionDto {
        principal: session.principal,
        catalog_token: session.catalog_token,
        warehouse: WarehouseDto {
            id: w.id,
            name: w.name,
            kind: w.kind,
            engine: w.engine,
            state: w.state,
            threads: w.threads,
            memory_gb: w.memory_gb,
        },
    }))
}

#[derive(Deserialize)]
pub struct DatabaseRequest {
    pub name: String,
}

#[derive(Serialize)]
pub struct DatabaseSessionDto {
    pub principal: String,
    pub instance_id: Uuid,
    pub database: String,
    pub state: &'static str,
    pub capacity: String,
}

async fn database_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<DatabaseRequest>,
) -> Result<Json<DatabaseSessionDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let d = s.services.gateway.database_session(c, &b.name).await?;
    Ok(Json(DatabaseSessionDto {
        principal: d.principal,
        instance_id: d.instance_id,
        database: d.database,
        state: d.state,
        capacity: d.capacity,
    }))
}

/// One reported entry (the gateway's HistoryEntry).
#[derive(Deserialize)]
pub struct EntryDto {
    pub statement_id: Uuid,
    pub account_id: Option<Uuid>,
    pub workspace_id: Uuid,
    pub principal: String,
    pub compute_id: Uuid,
    #[serde(default)]
    pub compute_name: String,
    pub source: String,
    pub statement_kind: String,
    #[serde(default)]
    pub tables: Vec<String>,
    pub status: String,
    pub error_class: Option<String>,
    pub started_at: i64,
    pub duration_ms: Option<i64>,
    pub rows: Option<i64>,
    pub bytes_read: Option<i64>,
}

#[derive(Deserialize)]
pub struct HistoryRequest {
    pub entries: Vec<EntryDto>,
}

async fn query_history(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<HistoryRequest>,
) -> Result<StatusCode, UcError> {
    gateway(&s, &headers)?;
    let bootstrap = s.services.tenancy.bootstrap().account_id;
    let mut entries = Vec::with_capacity(b.entries.len());
    for e in b.entries {
        let account = e.account_id.unwrap_or(bootstrap);
        s.services.tenancy.served(account).await?;
        entries.push((
            account,
            QueryHistoryEntry {
                statement_id: e.statement_id,
                workspace_id: e.workspace_id,
                principal: e.principal,
                compute_id: e.compute_id,
                compute_name: e.compute_name,
                source: e.source,
                statement_kind: e.statement_kind,
                tables: e.tables,
                status: e.status,
                error_class: e.error_class,
                started_at: e.started_at,
                duration_ms: e.duration_ms,
                rows: e.rows,
                bytes_read: e.bytes_read,
            },
        ));
    }
    s.services.insights.record(entries).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretKeyRequest {
    pub scope_id: Uuid,
    pub key: String,
    /// Epoch ms; null when the secret was deleted.
    pub updated_at: Option<i64>,
}

async fn secret_key(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<SecretKeyRequest>,
) -> Result<StatusCode, UcError> {
    let c = caller(&s, &headers).await?;
    s.services
        .gateway
        .record_secret_key(c, b.scope_id, &b.key, b.updated_at)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionSecretsRequest {
    pub name: String,
    /// Option names only.
    pub keys: Vec<String>,
    /// Epoch ms.
    pub updated_at: i64,
}

#[derive(Serialize)]
pub struct ConnectionSecretsDto {
    pub connection_id: Uuid,
}

async fn connection_secret_options(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<ConnectionSecretsRequest>,
) -> Result<Json<ConnectionSecretsDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let connection_id = s
        .services
        .gateway
        .record_connection_secrets(c, &b.name, &b.keys, b.updated_at)
        .await?;
    Ok(Json(ConnectionSecretsDto { connection_id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeletedSecretsRequest {
    #[serde(default)]
    pub after: i64,
    #[serde(default)]
    pub account_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct TombstoneDto {
    pub seq: i64,
    pub namespace: String,
}

#[derive(Serialize)]
pub struct DeletedSecretsDto {
    pub deletions: Vec<TombstoneDto>,
}

async fn deleted_secrets(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<DeletedSecretsRequest>,
) -> Result<Json<DeletedSecretsDto>, UcError> {
    gateway(&s, &headers)?;
    let found = s
        .services
        .gateway
        .deleted_secrets(b.after, b.account_id)
        .await?;
    let deletions = found
        .into_iter()
        .map(|t| TombstoneDto {
            seq: t.seq,
            namespace: t.namespace,
        })
        .collect();
    Ok(Json(DeletedSecretsDto { deletions }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiFunctionsRequest {}

/// The defaults the SQL task functions call; unset fields are null.
#[derive(Serialize)]
pub struct AiFunctionsDto {
    pub chat_endpoint: Option<String>,
    pub embedding_endpoint: Option<String>,
    pub task_endpoints: std::collections::BTreeMap<String, String>,
}

async fn ai_functions(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(_): Json<AiFunctionsRequest>,
) -> Result<Json<AiFunctionsDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let d = s.services.ai_functions.for_gateway(c).await?;
    Ok(Json(AiFunctionsDto {
        chat_endpoint: d.chat_endpoint,
        embedding_endpoint: d.embedding_endpoint,
        task_endpoints: d.task_endpoints,
    }))
}
