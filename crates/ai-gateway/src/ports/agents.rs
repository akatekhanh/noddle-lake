//! What agents (phase 17) and the review app need besides the gateway's
//! own services: tools reached as the caller (the managed MCP servers'
//! tools/list and tools/call), and the control plane's review and dataset
//! sessions. Every call acts for the caller's own data token.

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::domain::AiError;
use crate::domain::agents::ListedTool;

/// One tool call as the caller.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolInvocation {
    /// The managed MCP server path (`functions/<c>/<s>`, `sql`, ...).
    pub server: String,
    /// The serving endpoint that governs the call (the agent's).
    pub governing: String,
    pub warehouse: Option<Uuid>,
    pub tool: String,
    pub arguments: Map<String, Value>,
    /// Makes the call's own spans children of the agent's tool span.
    pub traceparent: Option<String>,
}

/// A tool's output as the model gets it; `is_error` when the tool failed
/// or the caller was refused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolOutput {
    pub text: String,
    pub is_error: bool,
}

/// Tools reached as the caller (tools/list trimming and tools/call checks).
#[async_trait::async_trait]
pub trait AgentTools: Send + Sync {
    /// The tools of `server` the caller may run.
    async fn list(
        &self,
        data_token: &str,
        server: &str,
        governing: &str,
        warehouse: Option<Uuid>,
    ) -> Result<Vec<ListedTool>, AiError>;
    /// Run one tool as the caller.
    async fn call(&self, data_token: &str, call: ToolInvocation) -> Result<ToolOutput, AiError>;
}

/// An endpoint's labels table as the AI channel's review session names it.
/// Tokens are secret.
#[derive(Clone, PartialEq, Eq)]
pub struct ReviewSession {
    pub principal: String,
    pub endpoint: String,
    pub assessments_table: Option<String>,
    pub assessments_table_id: Option<Uuid>,
    /// For the endpoint's creator (write sessions only).
    pub writer_token: Option<String>,
    /// For the caller.
    pub reader_token: String,
}

impl std::fmt::Debug for ReviewSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewSession")
            .field("principal", &self.principal)
            .field("assessments_table", &self.assessments_table)
            .finish_non_exhaustive()
    }
}

/// A dataset's table as the AI channel's dataset session names it, after
/// MODIFY. The token is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct DatasetSession {
    pub principal: String,
    pub table: String,
    pub table_id: Uuid,
    pub columns: Vec<String>,
    pub catalog_token: String,
}

impl std::fmt::Debug for DatasetSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatasetSession")
            .field("principal", &self.principal)
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

/// The control plane's sessions for labels and datasets (AI channel).
#[async_trait::async_trait]
pub trait ReviewControl: Send + Sync {
    /// The endpoint's labels table: `create` (labeling, CAN_QUERY) makes it
    /// on the first label; reading needs CAN_VIEW.
    async fn review_session(
        &self,
        data_token: &str,
        endpoint: &str,
        create: bool,
    ) -> Result<ReviewSession, AiError>;
    /// A registered dataset's table, after MODIFY as the caller.
    async fn dataset_session(
        &self,
        data_token: &str,
        table: &str,
    ) -> Result<DatasetSession, AiError>;
}
