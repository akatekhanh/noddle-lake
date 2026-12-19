//! Agents (phase 17, business-spec ai.agents): the definition the control
//! plane sends with the endpoint session (`AgentSpec`, openapi AgentConfig),
//! where each configured tool is found (`ToolServer`), the names the model
//! sees (`ToolNames`), the conversation of one run (`Conversation`) and its
//! steps (`Step`, openapi AgentRunStep). Spans are in `spans`, the answer
//! and its SSE events in `answer`. Pure.

pub mod answer;
pub mod spans;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::AiError;
use super::mcp::tools::tool_name;

/// Most bytes of a tool's output the model and the steps get.
pub const MAX_TOOL_OUTPUT: usize = 16 * 1024;
/// Most characters of a tool name the model sees (OpenAI's limit).
const MAX_NAME: usize = 64;

/// What a tool reaches (openapi AgentTool.type).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolType {
    UcFunction,
    VectorSearch,
    Mcp,
    QaSpace,
}

/// One configured tool.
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
    8
}

/// An agent version's definition, as the control plane checked it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSpec {
    /// `catalog.schema.model` and the version (set by the session).
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub system_prompt: String,
    pub chat_endpoint: String,
    #[serde(default)]
    pub tools: Vec<AgentTool>,
    #[serde(default = "default_steps")]
    pub max_steps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<serde_json::Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warehouse_id: Option<Uuid>,
}

/// The managed MCP server a configured tool is found on, and which of its
/// tools it is (None: every tool the caller may run).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolServer {
    /// `functions/<c>/<s>`, `vector-search/<c>/<s>`, `sql` or `qa-spaces/<id>`.
    pub path: String,
    /// The tool's name on that server.
    pub only: Option<String>,
}

/// `c`, `s`, `x` of `c.s.x`.
fn three(r: &str) -> Option<(&str, &str, &str)> {
    let mut p = r.splitn(3, '.');
    Some((p.next()?, p.next()?, p.next()?))
}

impl AgentTool {
    /// Where the tool is served (refs were checked by the control plane;
    /// a malformed one is INVALID here too).
    pub fn server(&self) -> Result<ToolServer, AiError> {
        let r = self.reference.trim();
        let bad = || AiError::Invalid(format!("INVALID_PARAMETER_VALUE: agent tool ref {r:?}"));
        Ok(match self.kind {
            ToolType::UcFunction => {
                let (c, s, f) = three(r).ok_or_else(bad)?;
                ToolServer {
                    path: format!("functions/{c}/{s}"),
                    only: Some(tool_name(f)),
                }
            }
            ToolType::VectorSearch => {
                let (c, s, i) = three(r).ok_or_else(bad)?;
                ToolServer {
                    path: format!("vector-search/{c}/{s}"),
                    only: Some(tool_name(i)),
                }
            }
            ToolType::QaSpace => {
                let id = Uuid::parse_str(r).map_err(|_| bad())?;
                ToolServer {
                    path: format!("qa-spaces/{id}"),
                    only: None,
                }
            }
            ToolType::Mcp => ToolServer {
                path: r.to_string(),
                only: None,
            },
        })
    }
}

/// A tool a server listed for the caller.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// A tool offered to the model: its name there, where it runs and what
/// it is called on its server.
#[derive(Clone, Debug, PartialEq)]
pub struct OfferedTool {
    pub name: String,
    pub server: String,
    pub tool: String,
    pub description: String,
    pub input_schema: Value,
}

impl OfferedTool {
    /// The OpenAI-compatible tool definition.
    pub fn definition(&self) -> Value {
        json!({"type": "function", "function": {
            "name": self.name,
            "description": self.description,
            "parameters": self.input_schema,
        }})
    }
}

/// A name the model may use: letters, digits, `_`, `-`, at most 64.
fn model_name(raw: &str) -> String {
    let mut n: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if n.is_empty() {
        n.push_str("tool");
    }
    n.truncate(MAX_NAME);
    n
}

/// The tools offered for one run, each under a name unique in the run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolNames {
    pub offered: Vec<OfferedTool>,
}

impl ToolNames {
    /// Offer `listed` from `server`, keeping `only` when set; `description`
    /// replaces the tools' own.
    pub fn offer(
        &mut self,
        server: &ToolServer,
        listed: Vec<ListedTool>,
        description: Option<&str>,
    ) {
        for t in listed {
            if server.only.as_ref().is_some_and(|o| *o != t.name) {
                continue;
            }
            let base = model_name(&t.name);
            let mut name = base.clone();
            let mut n = 2;
            while self.offered.iter().any(|o| o.name == name) {
                let suffix = format!("_{n}");
                let keep = MAX_NAME.saturating_sub(suffix.len()).min(base.len());
                name = format!("{}{suffix}", &base[..keep]);
                n += 1;
            }
            self.offered.push(OfferedTool {
                name,
                server: server.path.clone(),
                tool: t.name,
                description: description.map_or(t.description, str::to_string),
                input_schema: t.input_schema,
            });
        }
    }

    pub fn find(&self, name: &str) -> Option<&OfferedTool> {
        self.offered.iter().find(|o| o.name == name)
    }

    pub fn definitions(&self) -> Vec<Value> {
        self.offered.iter().map(OfferedTool::definition).collect()
    }
}

/// One tool call the model asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    /// The arguments as the model sent them (a JSON object, or an error).
    pub arguments: Result<Map<String, Value>, String>,
}

/// What one model turn answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    /// The assistant message, as it goes back into the conversation.
    pub message: Value,
    pub content: String,
    pub calls: Vec<ToolCallRequest>,
}

/// The text of a message's `content` (a string, or text parts).
pub fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

/// Read a chat completion's first choice.
pub fn read_turn(body: &Value) -> Option<Turn> {
    let message = body.get("choices")?.get(0)?.get("message")?.clone();
    let content = content_text(message.get("content").unwrap_or(&Value::Null));
    let calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|calls| {
            calls
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let f = &c["function"];
                    let raw = f["arguments"].as_str().unwrap_or("{}");
                    let arguments = match serde_json::from_str::<Value>(raw) {
                        Ok(Value::Object(m)) => Ok(m),
                        Ok(Value::Null) => Ok(Map::new()),
                        _ => Err(format!(
                            "the arguments of {} are not a JSON object",
                            f["name"]
                        )),
                    };
                    ToolCallRequest {
                        id: c["id"]
                            .as_str()
                            .map_or_else(|| format!("call_{i}"), String::from),
                        name: f["name"].as_str().unwrap_or_default().to_string(),
                        arguments,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Turn {
        message,
        content,
        calls,
    })
}

/// At most `max` bytes of `s`, cut at a character boundary.
pub fn capped(s: &str, max: usize) -> String {
    super::rows::cap(s.to_string(), max).0
}

/// A run's messages: the system prompt, then the caller's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    pub messages: Vec<Value>,
}

impl Conversation {
    /// The caller's `messages` after the agent's system prompt; INVALID
    /// without at least one message.
    pub fn start(spec: &AgentSpec, body: &Value) -> Result<Self, AiError> {
        let caller = body
            .get("messages")
            .and_then(Value::as_array)
            .filter(|m| !m.is_empty())
            .ok_or_else(|| {
                AiError::Invalid(
                    "INVALID_PARAMETER_VALUE: an agent takes chat messages (messages)".into(),
                )
            })?;
        let mut messages = Vec::with_capacity(caller.len() + 1);
        if !spec.system_prompt.trim().is_empty() {
            messages.push(json!({"role": "system", "content": spec.system_prompt}));
        }
        messages.extend(caller.iter().cloned());
        Ok(Self { messages })
    }

    /// The last user message's text (what the trace keeps as the request).
    pub fn request_text(&self) -> String {
        self.messages
            .iter()
            .rev()
            .find(|m| m["role"] == "user")
            .map(|m| content_text(&m["content"]))
            .unwrap_or_default()
    }

    /// The chat body of the next model turn.
    pub fn body(&self, spec: &AgentSpec, tools: &ToolNames) -> Value {
        let mut body = json!({
            "model": spec.chat_endpoint,
            "messages": self.messages,
        });
        if !tools.offered.is_empty() {
            body["tools"] = Value::Array(tools.definitions());
            body["tool_choice"] = json!("auto");
        }
        if let Some(t) = &spec.temperature {
            body["temperature"] = Value::Number(t.clone());
        }
        body
    }

    pub fn push(&mut self, message: Value) {
        self.messages.push(message);
    }

    /// A tool's output for the model.
    pub fn tool_result(&mut self, call_id: &str, output: &str) {
        self.messages.push(json!({
            "role": "tool",
            "tool_call_id": call_id,
            "content": capped(output, MAX_TOOL_OUTPUT),
        }));
    }
}

/// openapi AgentRunStep.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Step {
    pub index: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    pub tool_calls: u32,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub duration_ms: i64,
    pub span_id: String,
}

#[cfg(test)]
mod tests;
