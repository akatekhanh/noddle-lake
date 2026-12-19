//! What the MCP server (phase 16) needs besides the gateway's own services:
//! a data token for a caller who presents another token of the platform,
//! the caller's catalog session, the control plane's listings read as the
//! caller, statements on the query gateway as the caller, and the Q&A
//! spaces' ask operation. Every call acts for the caller's own token -
//! there is no shared identity.

use serde_json::Value;
use uuid::Uuid;

use crate::domain::AiError;
use crate::domain::mcp::tools::StatementParam;

/// One executeStatement call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementRequest {
    pub warehouse_id: Uuid,
    pub statement: String,
    pub catalog: Option<String>,
    pub schema: Option<String>,
    pub parameters: Vec<StatementParam>,
    pub row_limit: u32,
}

/// A finished statement (the query gateway's Statement, read whole).
#[derive(Clone, Debug, PartialEq)]
pub enum StatementOutcome {
    Succeeded {
        columns: Vec<String>,
        rows: Vec<Vec<Value>>,
        truncated: bool,
    },
    /// FAILED or CANCELLED: the gateway's error code and message.
    Failed { error_code: String, message: String },
}

/// What a Q&A space answered (askQaSpace's events, read whole).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceAnswer {
    pub conversation_id: Uuid,
    pub message_id: Option<Uuid>,
    pub status: Option<String>,
    pub sql: Option<String>,
    pub explanation: Option<String>,
    pub trusted: bool,
    pub trusted_question: Option<String>,
    pub tables_used: Vec<String>,
    pub warehouse_id: Option<Uuid>,
    /// The `error` event's code and message.
    pub error: Option<(String, String)>,
}

/// The platform as the MCP server reaches it; every call acts for the
/// caller's token.
#[async_trait::async_trait]
pub trait McpBackend: Send + Sync {
    /// createDataToken as the bearer's principal in its own workspace (a
    /// personal access token, an OAuth token or a platform token).
    async fn data_token(&self, bearer: &str) -> Result<String, AiError>;
    /// The AI channel's catalog session for the data token (None: this
    /// control plane mints none).
    async fn catalog_token(&self, data_token: &str) -> Result<Option<String>, AiError>;
    /// listFunctions of one schema (what the caller may see).
    async fn functions(
        &self,
        catalog_token: &str,
        catalog: &str,
        schema: &str,
    ) -> Result<Vec<Value>, AiError>;
    /// getFunction; None when the caller may not see it.
    async fn function(
        &self,
        catalog_token: &str,
        full_name: &str,
    ) -> Result<Option<Value>, AiError>;
    /// getEffectivePermissions of the caller on one securable; None when
    /// the caller may not see it.
    async fn effective(
        &self,
        catalog_token: &str,
        securable_type: &str,
        full_name: &str,
    ) -> Result<Option<Value>, AiError>;
    /// listVectorIndexes (those the caller may SELECT).
    async fn indexes(&self, catalog_token: &str) -> Result<Vec<Value>, AiError>;
    /// listComputes kind sql_warehouse (those the caller may use).
    async fn warehouses(&self, catalog_token: &str) -> Result<Vec<Value>, AiError>;
    /// getQaSpace; None when the caller may not see it.
    async fn space(&self, catalog_token: &str, id: Uuid) -> Result<Option<Value>, AiError>;
    /// executeStatement on the query gateway, waited for to the end.
    async fn execute(
        &self,
        data_token: &str,
        req: &StatementRequest,
    ) -> Result<StatementOutcome, AiError>;
    /// askQaSpace in a conversation of the caller (a new one when None).
    async fn ask_space(
        &self,
        data_token: &str,
        space: Uuid,
        conversation: Option<Uuid>,
        question: &str,
    ) -> Result<SpaceAnswer, AiError>;
}
