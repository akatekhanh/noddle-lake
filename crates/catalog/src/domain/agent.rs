//! An agent's definition (phase 17, business-spec ai.agents; openapi
//! AgentConfig): a model version of kind agent holds it. The AI gateway
//! runs it as a tool-calling loop as the caller; here it is only checked
//! for shape - the caller's rights on each tool are the gateway's question
//! when the agent runs. Pure.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

/// Most bytes of a system prompt.
pub const MAX_PROMPT_BYTES: usize = 32 * 1024;
/// Most tools one agent has.
pub const MAX_TOOLS: usize = 32;
/// The range of max_steps and its default.
pub const MAX_STEPS: u32 = 20;
pub const DEFAULT_STEPS: u32 = 8;
const MAX_REF: usize = 512;
const MAX_DESCRIPTION: usize = 2000;
const MAX_ENDPOINT_NAME: usize = 63;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(format!("INVALID_PARAMETER_VALUE: {}", msg.into()))
}

/// What a tool reaches (openapi AgentTool.type).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolType {
    UcFunction,
    VectorSearch,
    Mcp,
    QaSpace,
}

/// One tool of an agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTool {
    #[serde(rename = "type")]
    pub kind: ToolType,
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn default_steps() -> u32 {
    DEFAULT_STEPS
}

/// An agent's definition (openapi AgentConfig).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default)]
    pub system_prompt: String,
    pub chat_endpoint: String,
    #[serde(default)]
    pub tools: Vec<AgentTool>,
    #[serde(default = "default_steps")]
    pub max_steps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warehouse_id: Option<Uuid>,
}

/// A name part of `catalog.schema.object`: non-empty, no whitespace.
fn part_ok(p: &str) -> bool {
    !p.is_empty() && p.len() <= 255 && !p.chars().any(char::is_whitespace)
}

fn three_part(r: &str) -> bool {
    let parts: Vec<&str> = r.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| part_ok(p))
}

/// A managed MCP server path of the gateway.
fn mcp_path(r: &str) -> bool {
    let parts: Vec<&str> = r.split('/').collect();
    match parts.as_slice() {
        ["sql"] => true,
        ["functions" | "vector-search", c, s] => part_ok(c) && part_ok(s),
        ["qa-spaces", id] => Uuid::parse_str(id).is_ok(),
        _ => false,
    }
}

impl AgentTool {
    fn check(&self) -> Result<(), DomainError> {
        let r = self.reference.trim();
        if r.is_empty() || r.len() > MAX_REF {
            return Err(invalid(format!("a tool ref is 1 to {MAX_REF} characters")));
        }
        let ok = match self.kind {
            ToolType::UcFunction | ToolType::VectorSearch => three_part(r),
            ToolType::QaSpace => Uuid::parse_str(r).is_ok(),
            ToolType::Mcp => mcp_path(r),
        };
        if !ok {
            let shape = match self.kind {
                ToolType::UcFunction => "catalog.schema.function",
                ToolType::VectorSearch => "catalog.schema.index",
                ToolType::QaSpace => "a Q&A space id",
                ToolType::Mcp => {
                    "functions/<catalog>/<schema>, vector-search/<catalog>/<schema>, sql or qa-spaces/<id>"
                }
            };
            return Err(invalid(format!(
                "tools[].ref {r:?} must be {shape} for a {} tool",
                self.kind.as_str()
            )));
        }
        if self
            .description
            .as_ref()
            .is_some_and(|d| d.len() > MAX_DESCRIPTION)
        {
            return Err(invalid(format!(
                "a tool description is at most {MAX_DESCRIPTION} characters"
            )));
        }
        Ok(())
    }
}

impl ToolType {
    pub fn as_str(self) -> &'static str {
        match self {
            ToolType::UcFunction => "uc_function",
            ToolType::VectorSearch => "vector_search",
            ToolType::Mcp => "mcp",
            ToolType::QaSpace => "qa_space",
        }
    }
}

impl AgentConfig {
    /// Parse a request's `agent` document and check it.
    pub fn parse(v: serde_json::Value) -> Result<Self, DomainError> {
        let c: AgentConfig =
            serde_json::from_value(v).map_err(|e| invalid(format!("agent: {e}")))?;
        c.validated()
    }

    /// Check the definition; refs are trimmed.
    pub fn validated(mut self) -> Result<Self, DomainError> {
        let name = self.chat_endpoint.trim().to_string();
        let plain = name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if name.is_empty() || name.len() > MAX_ENDPOINT_NAME || !plain {
            return Err(invalid(
                "chat_endpoint must name a serving endpoint (1 to 63 letters, digits, '-' or '_')",
            ));
        }
        self.chat_endpoint = name;
        if self.system_prompt.len() > MAX_PROMPT_BYTES {
            return Err(invalid(format!(
                "system_prompt is at most {MAX_PROMPT_BYTES} bytes"
            )));
        }
        if !(1..=MAX_STEPS).contains(&self.max_steps) {
            return Err(invalid(format!("max_steps is 1 to {MAX_STEPS}")));
        }
        if self
            .temperature
            .is_some_and(|t| !(0.0..=2.0).contains(&t) || t.is_nan())
        {
            return Err(invalid("temperature is 0 to 2"));
        }
        if self.tools.len() > MAX_TOOLS {
            return Err(invalid(format!("an agent has at most {MAX_TOOLS} tools")));
        }
        for t in &mut self.tools {
            t.reference = t.reference.trim().to_string();
            t.check()?;
        }
        let mut seen = std::collections::BTreeSet::new();
        for t in &self.tools {
            if !seen.insert((t.kind.as_str(), t.reference.as_str())) {
                return Err(invalid(format!(
                    "tool {} {} is listed twice",
                    t.kind.as_str(),
                    t.reference
                )));
            }
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn agent(v: serde_json::Value) -> Result<AgentConfig, DomainError> {
        AgentConfig::parse(v)
    }

    // covers("AC-AI17-01")
    #[test]
    fn a_definition_is_checked_for_shape() {
        let ok = agent(json!({
            "system_prompt": "You answer sales questions.",
            "chat_endpoint": "chat",
            "tools": [
                {"type": "uc_function", "ref": " main.sales.revenue "},
                {"type": "vector_search", "ref": "main.docs.idx"},
                {"type": "qa_space", "ref": "0b7f3c2e-8a51-4d2f-9a35-1f2e3d4c5b6a"},
                {"type": "mcp", "ref": "functions/main/sales"},
                {"type": "mcp", "ref": "sql"}
            ]
        }))
        .unwrap();
        assert_eq!(ok.max_steps, DEFAULT_STEPS);
        assert_eq!(ok.tools[0].reference, "main.sales.revenue");
        let bad = [
            json!({"chat_endpoint": ""}),
            json!({"system_prompt": "x"}),
            json!({"chat_endpoint": "chat", "max_steps": 0}),
            json!({"chat_endpoint": "chat", "max_steps": 21}),
            json!({"chat_endpoint": "chat", "temperature": 3.0}),
            json!({"chat_endpoint": "chat", "tools": [{"type": "shell", "ref": "x"}]}),
            json!({"chat_endpoint": "chat", "tools": [{"type": "uc_function", "ref": "main.f"}]}),
            json!({"chat_endpoint": "chat", "tools": [{"type": "qa_space", "ref": "nope"}]}),
            json!({"chat_endpoint": "chat", "tools": [{"type": "mcp", "ref": "functions/main"}]}),
            json!({"chat_endpoint": "chat", "tools": [
                {"type": "mcp", "ref": "sql"}, {"type": "mcp", "ref": "sql"}]}),
            json!({"chat_endpoint": "a b"}),
        ];
        for b in bad {
            assert!(agent(b.clone()).is_err(), "{b}");
        }
        let many: Vec<_> = (0..33)
            .map(|i| json!({"type": "uc_function", "ref": format!("c.s.f{i}")}))
            .collect();
        assert!(agent(json!({"chat_endpoint": "chat", "tools": many})).is_err());
        let long = "x".repeat(MAX_PROMPT_BYTES + 1);
        assert!(agent(json!({"chat_endpoint": "chat", "system_prompt": long})).is_err());
    }

    #[test]
    fn a_definition_round_trips_with_the_contract_names() {
        let c = agent(json!({"chat_endpoint": "chat", "tools": [{"type": "mcp", "ref": "sql"}]}))
            .unwrap();
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["tools"][0]["type"], "mcp");
        assert_eq!(v["tools"][0]["ref"], "sql");
        assert_eq!(v["max_steps"], DEFAULT_STEPS);
    }
}
