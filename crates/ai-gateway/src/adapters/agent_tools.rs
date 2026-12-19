//! Agents' tools over the managed MCP service (phase 17): an agent's tool
//! is a tool of one of this gateway's MCP servers, listed and called as the
//! caller (tools/list trimming, tools/call checks), governed by the agent
//! endpoint - in process, no HTTP hop.

use std::sync::Arc;

use uuid::Uuid;

use crate::application::mcp::{McpError, McpService, Server, ToolCall};
use crate::domain::AiError;
use crate::domain::agents::ListedTool;
use crate::domain::mcp::tools::Scope;
use crate::ports::agents::{AgentTools, ToolInvocation, ToolOutput};

pub struct McpTools {
    mcp: Arc<McpService>,
}

impl McpTools {
    pub fn new(mcp: Arc<McpService>) -> Self {
        Self { mcp }
    }
}

/// The scope a server path names.
pub fn scope(path: &str) -> Result<Scope, AiError> {
    let parts: Vec<&str> = path.trim().split('/').collect();
    let named = |s: &str| !s.is_empty();
    match parts.as_slice() {
        ["sql"] => Ok(Scope::Sql),
        ["functions", c, s] if named(c) && named(s) => Ok(Scope::Functions {
            catalog: (*c).into(),
            schema: (*s).into(),
        }),
        ["vector-search", c, s] if named(c) && named(s) => Ok(Scope::VectorSearch {
            catalog: (*c).into(),
            schema: (*s).into(),
        }),
        ["qa-spaces", id] => Uuid::parse_str(id)
            .map(|id| Scope::QaSpace { id })
            .map_err(|_| AiError::Invalid(format!("INVALID_PARAMETER_VALUE: MCP server {path}"))),
        _ => Err(AiError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: {path} is not an MCP server of this gateway"
        ))),
    }
}

fn server(path: &str, governing: &str, warehouse: Option<Uuid>) -> Result<Server, AiError> {
    Ok(Server {
        scope: scope(path)?,
        endpoint: Some(governing.to_string()),
        warehouse,
    })
}

#[async_trait::async_trait]
impl AgentTools for McpTools {
    async fn list(
        &self,
        data_token: &str,
        path: &str,
        governing: &str,
        warehouse: Option<Uuid>,
    ) -> Result<Vec<ListedTool>, AiError> {
        let s = server(path, governing, warehouse)?;
        let caller = self.mcp.caller(data_token).await?;
        let tools = self.mcp.list_tools(&caller, &s).await?;
        Ok(tools
            .into_iter()
            .map(|t| ListedTool {
                name: t.name,
                description: t.description,
                input_schema: t.input_schema,
            })
            .collect())
    }

    async fn call(&self, data_token: &str, call: ToolInvocation) -> Result<ToolOutput, AiError> {
        let s = server(&call.server, &call.governing, call.warehouse)?;
        let caller = self.mcp.caller(data_token).await?;
        let request = ToolCall {
            name: call.tool,
            arguments: call.arguments,
            traceparent: call.traceparent,
        };
        match self.mcp.call_tool(&caller, &s, request).await {
            Ok(r) => Ok(ToolOutput {
                text: r.text,
                is_error: r.is_error,
            }),
            Err(McpError::UnknownTool(name)) => Ok(ToolOutput {
                text: format!("unknown tool {name}"),
                is_error: true,
            }),
            Err(McpError::Ai(e)) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_paths_name_scopes() {
        assert_eq!(scope("sql").unwrap(), Scope::Sql);
        assert!(matches!(
            scope("functions/main/sales").unwrap(),
            Scope::Functions { .. }
        ));
        assert!(matches!(
            scope("vector-search/main/docs").unwrap(),
            Scope::VectorSearch { .. }
        ));
        assert!(matches!(
            scope("qa-spaces/0b7f3c2e-8a51-4d2f-9a35-1f2e3d4c5b6a").unwrap(),
            Scope::QaSpace { .. }
        ));
        for bad in [
            "",
            "functions/main",
            "qa-spaces/x",
            "http://evil/mcp",
            "functions//s",
        ] {
            assert!(scope(bad).is_err(), "{bad}");
        }
    }
}
