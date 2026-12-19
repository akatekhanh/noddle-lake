//! The control plane's gateway channel (metastore `/internal/gateway/v1`):
//! every call carries a fresh service token (`X-Lake-Gateway-Token`, signed
//! with the data-token key); calls made for a caller also forward the
//! caller's data token as the bearer. The gateway dials the control plane,
//! never the other way round (P-BOUNDARY-01). Nothing M2 is sent: history
//! entries carry no text, rows, messages or profiles.

use crate::domain::statements::HistoryEntry;
use crate::domain::token::sign_service;
use crate::ports::warehouse::{
    ControlError, ControlPlane, DatabaseSession, Warehouse, WarehouseSession,
};
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Header that carries the gateway's service token.
pub const SERVICE_HEADER: &str = "x-lake-gateway-token";

pub struct ControlChannel {
    http: reqwest::Client,
    base: String,
    key: Vec<u8>,
}

#[derive(Deserialize)]
struct WarehouseDto {
    id: Uuid,
    name: String,
    kind: String,
    engine: String,
    state: String,
    threads: Option<u32>,
    memory_gb: Option<u32>,
}

#[derive(Deserialize)]
struct WarehouseSessionDto {
    principal: String,
    warehouse: WarehouseDto,
    catalog_token: String,
}

#[derive(Deserialize)]
struct DatabaseSessionDto {
    principal: String,
    instance_id: Uuid,
    database: String,
    state: String,
    capacity: String,
}

#[derive(Serialize)]
struct HistoryBody<'a> {
    entries: &'a [HistoryEntry],
}

#[derive(Deserialize)]
struct ErrorDto {
    #[serde(default)]
    message: String,
}

fn unavailable(e: reqwest::Error) -> ControlError {
    ControlError::Unavailable(e.without_url().to_string())
}

impl ControlChannel {
    /// `base` is the metastore's base URL; `key` the data-token key.
    pub fn new(http: reqwest::Client, base: &str, key: Vec<u8>) -> Self {
        Self {
            http,
            base: format!("{}/internal/gateway/v1", base.trim_end_matches('/')),
            key,
        }
    }

    fn service_token(&self) -> Result<String, ControlError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        sign_service(&self.key, now)
            .map_err(|_| ControlError::Unavailable("cannot sign the service token".into()))
    }

    pub(super) async fn post<B: Serialize, A: DeserializeOwned>(
        &self,
        path: &str,
        data_token: Option<&str>,
        body: &B,
    ) -> Result<Option<A>, ControlError> {
        let mut request = self
            .http
            .post(format!("{}/{path}", self.base))
            .header(SERVICE_HEADER, self.service_token()?)
            .json(body);
        if let Some(token) = data_token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(unavailable)?;
        let status = response.status();
        if status == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if status.is_success() {
            return Ok(Some(response.json().await.map_err(unavailable)?));
        }
        let message = response
            .json::<ErrorDto>()
            .await
            .map(|e| e.message)
            .unwrap_or_default();
        Err(match status {
            StatusCode::UNAUTHORIZED => ControlError::Unauthenticated(message),
            StatusCode::FORBIDDEN => ControlError::PermissionDenied(message),
            StatusCode::NOT_FOUND => ControlError::NotFound(message),
            StatusCode::BAD_REQUEST => ControlError::Invalid(message),
            other => ControlError::Unavailable(format!("{path} answered {other}")),
        })
    }
}

pub(super) fn missing(path: &str) -> ControlError {
    ControlError::Unavailable(format!("{path} answered no body"))
}

#[async_trait::async_trait]
impl ControlPlane for ControlChannel {
    async fn warehouse_session(
        &self,
        data_token: &str,
        warehouse: Uuid,
        statement: Uuid,
    ) -> Result<WarehouseSession, ControlError> {
        let path = "warehouse-session";
        let body = serde_json::json!({ "warehouse_id": warehouse, "statement_id": statement });
        let dto: WarehouseSessionDto = self
            .post(path, Some(data_token), &body)
            .await?
            .ok_or_else(|| missing(path))?;
        let w = dto.warehouse;
        Ok(WarehouseSession {
            principal: dto.principal,
            catalog_token: dto.catalog_token,
            warehouse: Warehouse {
                id: w.id,
                name: w.name,
                kind: w.kind,
                engine: w.engine,
                state: w.state,
                threads: w.threads,
                memory_gb: w.memory_gb,
            },
        })
    }

    async fn database_session(
        &self,
        data_token: &str,
        name: &str,
    ) -> Result<DatabaseSession, ControlError> {
        let path = "database-session";
        let body = serde_json::json!({ "name": name });
        let dto: DatabaseSessionDto = self
            .post(path, Some(data_token), &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(DatabaseSession {
            principal: dto.principal,
            instance_id: dto.instance_id,
            database: dto.database,
            state: dto.state,
            capacity: dto.capacity,
        })
    }

    async fn report_history(&self, entries: &[HistoryEntry]) -> Result<(), ControlError> {
        let _: Option<serde_json::Value> = self
            .post("query-history", None, &HistoryBody { entries })
            .await?;
        Ok(())
    }

    async fn foreign_tables(
        &self,
        data_token: &str,
        tables: &[String],
    ) -> Result<crate::ports::foreign::ForeignReads, ControlError> {
        self.foreign_reads(data_token, tables).await
    }

    /// `POST ai-functions {}`: the defaults of the token's workspace (M1,
    /// endpoint names only); a metastore without the route has none.
    async fn ai_function_settings(
        &self,
        data_token: &str,
    ) -> Result<lake_worker::ai_sql::AiDefaults, ControlError> {
        let body = serde_json::json!({});
        match self.post("ai-functions", Some(data_token), &body).await {
            Ok(dto) => Ok(dto.unwrap_or_default()),
            Err(ControlError::NotFound(_)) => Ok(lake_worker::ai_sql::AiDefaults::default()),
            Err(e) => Err(e),
        }
    }

    /// `POST metric-views {tables}` (phase 15).
    async fn metric_views(
        &self,
        data_token: &str,
        tables: &[String],
    ) -> Result<Vec<crate::ports::warehouse::StatementMetricView>, ControlError> {
        self.statement_metric_views(data_token, tables).await
    }
}

#[async_trait::async_trait]
impl crate::ports::secrets::SecretKeyRegistry for ControlChannel {
    /// `POST secret-key`: the key name and time only, never the value.
    async fn record_secret_key(
        &self,
        data_token: &str,
        scope: Uuid,
        key: &str,
        updated_at: Option<i64>,
    ) -> Result<(), ControlError> {
        let body = serde_json::json!({ "scope_id": scope, "key": key, "updated_at": updated_at });
        let _: Option<serde_json::Value> = self.post("secret-key", Some(data_token), &body).await?;
        Ok(())
    }

    /// `POST connection-secret-options`: the option names and time only.
    async fn record_connection_secrets(
        &self,
        data_token: &str,
        name: &str,
        keys: &[String],
        updated_at: i64,
    ) -> Result<Uuid, ControlError> {
        let path = "connection-secret-options";
        let body = serde_json::json!({ "name": name, "keys": keys, "updated_at": updated_at });
        let dto: ConnectionDto = self
            .post(path, Some(data_token), &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(dto.connection_id)
    }
}

#[derive(Deserialize)]
struct ConnectionDto {
    connection_id: Uuid,
}

#[derive(Deserialize)]
struct TombstoneDto {
    seq: i64,
    namespace: String,
}

#[derive(Deserialize)]
struct TombstonesDto {
    deletions: Vec<TombstoneDto>,
}

#[async_trait::async_trait]
impl crate::ports::secrets::SecretTombstones for ControlChannel {
    /// `POST deleted-secrets {after, account_id}` with the service token
    /// only: ids of deleted scopes and connections, never a value.
    async fn deleted_since(
        &self,
        after: i64,
        account: Option<Uuid>,
    ) -> Result<Vec<crate::ports::secrets::Tombstone>, ControlError> {
        let path = "deleted-secrets";
        let body = serde_json::json!({ "after": after, "account_id": account });
        let dto: TombstonesDto = self
            .post(path, None, &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(dto
            .deletions
            .into_iter()
            .map(|t| crate::ports::secrets::Tombstone {
                seq: t.seq,
                namespace: t.namespace,
            })
            .collect())
    }
}
