//! The managed MCP server (phase 16, business-spec ai.mcp): tools/list and
//! tools/call of one server URL, as the token's principal.
//!
//! - Callers present their own token: a data token, or a personal access
//!   token, an OAuth token or a platform token, exchanged here for a data
//!   token of the same principal and workspace (createDataToken as that
//!   token; cached until shortly before it expires). There is no shared
//!   identity.
//! - tools/list is security-trimmed (`scopes`): the catalog's listings are
//!   read with a catalog session of the caller, and a tool is listed only
//!   when the caller may run it.
//! - tools/call runs every check as the caller: EXECUTE (here), and the
//!   query gateway's SELECT, policies and CAN_USE, or the vector service's
//!   SELECT, or the Q&A space's CAN_RUN. Refusals are errors naming the
//!   privilege; a tool's own failure is a result with isError.
//! - Governance (`govern`): a per-caller call limit on every request, and
//!   on tools/call the rate limits, guardrails, usage, inference table and
//!   traces of the serving endpoint the server URL names (`?endpoint=`).

mod govern;
mod scopes;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::Clock;
use super::limiter::Limiter;
use super::vector::VectorService;
use crate::domain::AiError;
use crate::domain::mcp::results::ToolResult;
use crate::domain::mcp::tools::{Scope, Tool};
use crate::ports::mcp::McpBackend;
use crate::ports::{Authorizer, ControlPlane, LakeRows};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::domain::token::DataClaims;

/// The data plane operator's MCP settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McpSettings {
    /// Requests per minute per caller, on every MCP server of this gateway.
    pub calls_per_minute: u32,
    /// Most rows a SQL result returns.
    pub max_rows: u32,
    /// Refuse a tools/call whose server URL names no governing endpoint.
    pub require_endpoint: bool,
}

impl Default for McpSettings {
    fn default() -> Self {
        Self {
            calls_per_minute: 120,
            max_rows: 1000,
            require_endpoint: false,
        }
    }
}

/// What the MCP service is built from.
#[derive(Clone)]
pub struct McpDeps {
    pub gate: TokenGate,
    pub authorizer: Arc<dyn Authorizer>,
    pub control: Arc<dyn ControlPlane>,
    pub backend: Arc<dyn McpBackend>,
    /// Vector index queries, as the caller.
    pub vector: Arc<VectorService>,
    /// Inference and trace rows of the governing endpoint.
    pub rows: Arc<dyn LakeRows>,
    pub clock: Clock,
    pub settings: McpSettings,
}

/// One server URL: its scope and options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub scope: Scope,
    /// The serving endpoint whose gateway settings govern tool calls.
    pub endpoint: Option<String>,
    /// The SQL warehouse functions and SQL run on, unless a call names one.
    pub warehouse: Option<Uuid>,
}

/// One tools/call: the tool, its arguments and the caller's trace context.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub name: String,
    pub arguments: Map<String, Value>,
    pub traceparent: Option<String>,
}

/// A verified caller and the data token every call acts with.
#[derive(Clone)]
pub struct Caller {
    pub token: String,
    pub claims: DataClaims,
}

impl std::fmt::Debug for Caller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Caller")
            .field("principal", &self.claims.sub)
            .field("workspace", &self.claims.ws)
            .finish_non_exhaustive()
    }
}

/// Why a tools/call has no result.
#[derive(Debug, PartialEq, Eq)]
pub enum McpError {
    /// The server has no such tool, or not for this caller.
    UnknownTool(String),
    Ai(AiError),
}

impl From<AiError> for McpError {
    fn from(e: AiError) -> Self {
        Self::Ai(e)
    }
}

/// Exchanged data tokens by the bearer's hash: (data token, expiry seconds).
type TokenCache = Mutex<HashMap<[u8; 32], (String, i64)>>;

/// Most exchanged tokens kept.
const MAX_CACHED: usize = 4096;
/// An exchanged token is not reused in its last minute.
const REUSE_MARGIN_SECS: i64 = 60;

const NO_TOKEN: &str =
    "UNAUTHENTICATED: send a data token, a personal access token or an OAuth token as the bearer";

/// Serves the MCP servers.
pub struct McpService {
    deps: McpDeps,
    limiter: Limiter,
    tokens: TokenCache,
}

/// A personal access token or a service principal's OAuth token.
fn identity_token(bearer: &str) -> bool {
    bearer.starts_with("pat:") || bearer.starts_with("oauth:")
}

/// A token the control plane can exchange: `pat:`, `oauth:` or a platform
/// token (compact JWS); a data token has two segments, not three.
fn exchangeable(bearer: &str) -> bool {
    identity_token(bearer) || bearer.split('.').count() == 3
}

impl McpService {
    pub fn new(deps: McpDeps) -> Self {
        Self {
            deps,
            limiter: Limiter::default(),
            tokens: Mutex::new(HashMap::new()),
        }
    }

    pub fn settings(&self) -> McpSettings {
        self.deps.settings
    }

    fn now_secs(&self) -> i64 {
        (self.deps.clock)() / 1000
    }

    fn verified(&self, token: String) -> Result<Caller, AiError> {
        let claims = self.deps.gate.verify(&token, self.now_secs())?;
        self.deps.gate.store(&claims)?;
        Ok(Caller { token, claims })
    }

    /// The caller of a request, from its bearer token.
    pub async fn caller(&self, bearer: &str) -> Result<Caller, AiError> {
        // A data token: its account pin decides (another account's token is
        // refused as such, not exchanged).
        if !identity_token(bearer) {
            match self.deps.gate.verify(bearer, self.now_secs()) {
                Ok(_) => return self.verified(bearer.to_string()),
                Err(e) if bearer.split('.').count() == 2 => return Err(e.into()),
                Err(_) if !exchangeable(bearer) => {
                    return Err(AiError::Unauthenticated(NO_TOKEN.into()));
                }
                Err(_) => {}
            }
        }
        let key: [u8; 32] = Sha256::digest(bearer.as_bytes()).into();
        let now = self.now_secs();
        let cached = self.tokens.lock().ok().and_then(|m| {
            m.get(&key)
                .filter(|(_, exp)| *exp - REUSE_MARGIN_SECS > now)
                .map(|(t, _)| t.clone())
        });
        if let Some(token) = cached
            && let Ok(c) = self.verified(token)
        {
            return Ok(c);
        }
        let token = self.deps.backend.data_token(bearer).await?;
        let caller = self.verified(token)?;
        if let Ok(mut m) = self.tokens.lock() {
            if m.len() >= MAX_CACHED {
                m.retain(|_, (_, exp)| *exp - REUSE_MARGIN_SECS > now);
            }
            if m.len() < MAX_CACHED {
                m.insert(key, (caller.token.clone(), caller.claims.exp));
            }
        }
        Ok(caller)
    }

    /// The tools the caller may run on `server`, by name.
    pub async fn list_tools(&self, caller: &Caller, server: &Server) -> Result<Vec<Tool>, AiError> {
        self.baseline(caller)?;
        let mut tools = self.list_scope(caller, server).await?;
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools.dedup_by(|a, b| a.name == b.name);
        Ok(tools)
    }

    /// Run a tool as the caller, governed.
    pub async fn call_tool(
        &self,
        caller: &Caller,
        server: &Server,
        call: ToolCall,
    ) -> Result<ToolResult, McpError> {
        let ToolCall {
            name,
            arguments: mut args,
            traceparent,
        } = call;
        let (name, traceparent) = (name.as_str(), traceparent.as_deref());
        self.baseline(caller)?;
        let mut governed = self.govern(caller, server, name, traceparent).await?;
        let request = Value::Object(args.clone());
        if let Err(blocked) = governed.guard_input(&mut args) {
            self.finish(caller, &governed, "guardrail_blocked", request);
            return Err(AiError::PermissionDenied(format!("PERMISSION_DENIED: {blocked}")).into());
        }
        let arguments = Value::Object(args.clone());
        let outcome = match self.call_scope(caller, server, name, args).await {
            Err(McpError::Ai(AiError::Invalid(m))) => Ok(ToolResult::failed(m)),
            other => other,
        };
        let mut result = match outcome {
            Ok(r) => r,
            Err(e) => {
                self.finish(caller, &governed, govern::status_of(&e), arguments);
                return Err(e);
            }
        };
        if let Err(blocked) = governed.guard_output(&mut result) {
            self.finish(caller, &governed, "guardrail_blocked", arguments);
            return Err(AiError::PermissionDenied(format!("PERMISSION_DENIED: {blocked}")).into());
        }
        governed.response = result.summary();
        let status = if result.is_error { "tool_error" } else { "ok" };
        self.finish(caller, &governed, status, arguments);
        Ok(result)
    }
}
