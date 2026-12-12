//! What the AI gateway's use cases need: the control plane's AI channel,
//! the data plane's provider keys, OpenAI-compatible providers and the
//! payload log. OpenFGA (`Authorizer`) and the DuckDB warehouse engine
//! (`WarehouseEngine`) are the query gateway's ports, reused.

use serde_json::Value;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::domain::AiError;
use crate::domain::config::ServingConfig;

pub use lake_query_gateway::ports::warehouse::{Cancel, EngineRun, WarehouseEngine};
pub use lake_query_gateway::ports::{Authorizer, AuthzError, StoreRef};

/// A connection an endpoint calls through: id and non-secret base URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionInfo {
    pub id: Uuid,
    pub name: String,
    pub base_url: Option<String>,
}

/// One endpoint as the control plane answers for a caller with CAN_QUERY.
#[derive(Clone, Debug, PartialEq)]
pub struct EndpointSession {
    /// The caller's principal name.
    pub principal: String,
    pub endpoint_id: Uuid,
    pub name: String,
    pub config: ServingConfig,
    pub connections: Vec<ConnectionInfo>,
}

/// One index as the control plane answers for a caller with SELECT on it.
/// `catalog_token` is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct IndexSession {
    pub principal: String,
    pub index_id: Uuid,
    /// The index table's catalog id (`table:<id>` in OpenFGA).
    pub table_id: Uuid,
    /// `catalog.schema.table`.
    pub table: String,
    pub catalog: String,
    pub primary_key: String,
    pub text_column: Option<String>,
    pub embedding_endpoint: Option<String>,
    pub embedding_dimension: Option<u32>,
    pub catalog_token: String,
}

impl std::fmt::Debug for IndexSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndexSession")
            .field("principal", &self.principal)
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

/// One call's usage, as reported to the control plane (M1: counts only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageReport {
    pub endpoint: String,
    pub request_id: Uuid,
    pub served_entity: Option<String>,
    /// Epoch milliseconds.
    pub at: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub latency_ms: i64,
    /// `ok`, or a short error code.
    pub status: String,
}

/// The control plane's AI channel (metastore `/internal/ai/v1`); every
/// call acts for the caller's data token.
#[async_trait::async_trait]
pub trait ControlPlane: Send + Sync {
    /// The endpoint `name` of the token's workspace, after CAN_QUERY.
    async fn endpoint_session(
        &self,
        data_token: &str,
        name: &str,
    ) -> Result<EndpointSession, AiError>;
    /// The index `name` and a catalog token, after SELECT.
    async fn index_session(&self, data_token: &str, name: &str) -> Result<IndexSession, AiError>;
    /// Record one call's usage.
    async fn report_usage(&self, data_token: &str, report: &UsageReport) -> Result<(), AiError>;
}

/// Provider keys of the data plane's secret store, by connection id. A key
/// is never logged, echoed or sent anywhere but its provider.
pub trait ProviderKeys: Send + Sync {
    /// The key of the connection, when this data plane holds one.
    fn key(&self, connection: Uuid) -> Result<Option<String>, AiError>;
}

/// One provider call. `key` is secret.
#[derive(Clone, PartialEq)]
pub struct ProviderCall {
    pub base_url: String,
    /// `chat/completions`, `completions` or `embeddings`.
    pub path: &'static str,
    pub key: String,
    pub body: Value,
}

impl std::fmt::Debug for ProviderCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderCall")
            .field("base_url", &self.base_url)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// A provider's whole answer: its HTTP status and JSON body.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderReply {
    pub status: u16,
    pub body: Value,
}

/// Chunks of a provider's SSE stream, in order; an error ends it.
pub type ByteStream = mpsc::Receiver<Result<Vec<u8>, String>>;

/// A streamed answer: the provider's status and its byte stream.
pub struct ProviderStream {
    pub status: u16,
    pub chunks: ByteStream,
}

/// An OpenAI-compatible model API.
#[async_trait::async_trait]
pub trait Provider: Send + Sync {
    /// Call and read the whole JSON answer.
    async fn call(&self, call: ProviderCall) -> Result<ProviderReply, AiError>;
    /// Call with `stream: true` and pass the bytes through as they come.
    async fn stream(&self, call: ProviderCall) -> Result<ProviderStream, AiError>;
}

/// One logged call (payload logging, M2: stays in the data plane).
#[derive(Clone, Debug, PartialEq)]
pub struct PayloadRecord {
    pub request_id: Uuid,
    /// The caller's account (None for a pre-phase-5 token).
    pub account_id: Option<Uuid>,
    pub workspace_id: Uuid,
    pub endpoint: String,
    pub principal: String,
    pub served_entity: Option<String>,
    /// Epoch milliseconds.
    pub at: i64,
    pub status: String,
    /// The HTTP status the caller got.
    pub status_code: u16,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub latency_ms: i64,
    pub request: Value,
    pub response: Value,
}

/// Where endpoints with payload logging keep their calls.
#[async_trait::async_trait]
pub trait PayloadLog: Send + Sync {
    /// Append one call.
    async fn append(&self, record: &PayloadRecord) -> Result<(), String>;
}
