//! The Model Context Protocol's JSON-RPC 2.0 layer over Streamable HTTP
//! (phase 16), as a dual-era server: the current revision (2026-07-28 -
//! stateless, the version and client capabilities in every request's
//! `_meta`, mirrored in the `MCP-Protocol-Version`, `Mcp-Method` and
//! `Mcp-Name` headers, `server/discover`, `resultType` on results) and the
//! handshake revisions up to 2025-11-25 (`initialize`, no session id is
//! ever minted). Pure: parsing, era selection, header validation and the
//! shape of results and errors.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

/// The current (modern) revision.
pub const MODERN: &str = "2026-07-28";
/// Handshake revisions served, newest first.
pub const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
/// What a request without `MCP-Protocol-Version` and `_meta` speaks.
pub const HEADERLESS: &str = "2025-03-26";

pub const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// The server's self-description (serverInfo; never used for decisions).
pub const SERVER_NAME: &str = "lake-ai-gateway";

/// JSON-RPC and MCP error codes. Ours sit outside the JSON-RPC reserved
/// range (-32768 to -32000), as the specification asks of new codes.
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    pub const HEADER_MISMATCH: i64 = -32020;
    pub const UNSUPPORTED_VERSION: i64 = -32022;
    pub const UNAUTHENTICATED: i64 = -31001;
    pub const PERMISSION_DENIED: i64 = -31003;
    pub const NOT_FOUND: i64 = -31004;
    pub const FAILED_PRECONDITION: i64 = -31009;
    pub const RESOURCE_EXHAUSTED: i64 = -31029;
    pub const UNAVAILABLE: i64 = -31503;
}

/// A JSON-RPC error with the HTTP status it is sent with.
#[derive(Clone, Debug, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
    pub http: u16,
    /// Seconds, for a rate-limited call (Retry-After).
    pub retry_after: Option<u64>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>, http: u16) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
            http,
            retry_after: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    fn mismatch(what: impl Into<String>) -> Self {
        Self::new(
            code::HEADER_MISMATCH,
            format!("Header mismatch: {}", what.into()),
            400,
        )
    }
}

/// Which protocol era a request is served in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Era {
    /// The current revision: stateless, results carry `resultType`.
    Modern,
    /// A handshake revision (the negotiated version).
    Legacy(String),
}

impl Era {
    pub fn version(&self) -> &str {
        match self {
            Era::Modern => MODERN,
            Era::Legacy(v) => v,
        }
    }
}

/// One JSON-RPC request (an id that is a string or a number).
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: Value,
    pub method: String,
    pub params: Map<String, Value>,
}

impl Request {
    pub fn meta(&self) -> Option<&Map<String, Value>> {
        self.params.get("_meta").and_then(Value::as_object)
    }

    /// `params.name` (tools/call).
    pub fn name(&self) -> Option<&str> {
        self.params.get("name").and_then(Value::as_str)
    }
}

/// What one POST body is.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    Request(Request),
    /// No id: answered 202 with no body.
    Notification(String),
}

/// The MCP headers of a POST, Base64 sentinels already decoded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct McpHeaders {
    pub protocol_version: Option<String>,
    pub method: Option<String>,
    pub name: Option<String>,
}

/// A header value as sent: `=?base64?<b64>?=` is decoded (UTF-8); None
/// when the sentinel does not decode.
pub fn decode_header(value: &str) -> Option<String> {
    match value
        .strip_prefix("=?base64?")
        .and_then(|v| v.strip_suffix("?="))
    {
        Some(encoded) => STANDARD
            .decode(encoded)
            .ok()
            .and_then(|b| String::from_utf8(b).ok()),
        None => Some(value.to_string()),
    }
}

/// Parse one POST body: a single request or notification (no batches).
pub fn parse(body: &[u8]) -> Result<Incoming, RpcError> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| RpcError::new(code::PARSE_ERROR, "Parse error", 400))?;
    let invalid = |m: &str| RpcError::new(code::INVALID_REQUEST, m, 400);
    let Value::Object(mut msg) = value else {
        return Err(invalid(
            "Invalid Request: send one JSON-RPC object (batches are not supported)",
        ));
    };
    if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(invalid("Invalid Request: jsonrpc must be \"2.0\""));
    }
    let Some(method) = msg.get("method").and_then(Value::as_str).map(String::from) else {
        return Err(invalid(
            "Invalid Request: a method is required (responses are never sent to a server)",
        ));
    };
    let params = match msg.remove("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(p)) => p,
        Some(_) => return Err(invalid("Invalid Request: params must be an object")),
    };
    match msg.remove("id") {
        None => Ok(Incoming::Notification(method)),
        Some(id @ (Value::String(_) | Value::Number(_))) => {
            Ok(Incoming::Request(Request { id, method, params }))
        }
        Some(_) => Err(invalid("Invalid Request: id must be a string or a number")),
    }
}

/// The versions this server speaks, newest first.
pub fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN)
        .chain(LEGACY.iter().copied())
        .collect()
}

fn unsupported(requested: &str) -> RpcError {
    RpcError::new(
        code::UNSUPPORTED_VERSION,
        "Unsupported protocol version",
        400,
    )
    .with_data(json!({ "supported": supported(), "requested": requested }))
}

/// The handshake version answered to `initialize`: the client's when served,
/// else the newest handshake revision (the client then decides).
pub fn negotiate(requested: Option<&str>) -> String {
    match requested {
        Some(v) if LEGACY.contains(&v) => v.to_string(),
        _ => LEGACY[0].to_string(),
    }
}

/// The era a request is served in, after the current revision's header
/// validation (400 HeaderMismatch, Invalid params or Unsupported version).
pub fn era(req: &Request, headers: &McpHeaders) -> Result<Era, RpcError> {
    if req.method == "initialize" {
        let requested = req.params.get("protocolVersion").and_then(Value::as_str);
        return Ok(Era::Legacy(negotiate(requested)));
    }
    let declared = req
        .meta()
        .and_then(|m| m.get(META_VERSION))
        .and_then(Value::as_str);
    let version = match (declared, headers.protocol_version.as_deref()) {
        (Some(v), _) => v,
        (None, Some(MODERN)) => {
            return Err(RpcError::new(
                code::INVALID_PARAMS,
                format!("Invalid params: _meta[\"{META_VERSION}\"] is required"),
                400,
            ));
        }
        (None, header) => header.unwrap_or(HEADERLESS),
    };
    if version == MODERN {
        validate_modern(req, headers)?;
        return Ok(Era::Modern);
    }
    if LEGACY.contains(&version) {
        return Ok(Era::Legacy(version.to_string()));
    }
    Err(unsupported(version))
}

/// The current revision's per-request rules: required `_meta` fields and
/// headers that match the body.
fn validate_modern(req: &Request, headers: &McpHeaders) -> Result<(), RpcError> {
    match headers.protocol_version.as_deref() {
        Some(MODERN) => {}
        Some(other) => {
            return Err(RpcError::mismatch(format!(
                "MCP-Protocol-Version header value '{other}' does not match body value '{MODERN}'"
            )));
        }
        None => {
            return Err(RpcError::mismatch(
                "the MCP-Protocol-Version header is missing",
            ));
        }
    }
    let capabilities = req.meta().and_then(|m| m.get(META_CAPABILITIES));
    if !capabilities.is_some_and(Value::is_object) {
        return Err(RpcError::new(
            code::INVALID_PARAMS,
            format!("Invalid params: _meta[\"{META_CAPABILITIES}\"] is required"),
            400,
        ));
    }
    match headers.method.as_deref() {
        Some(m) if m == req.method => {}
        Some(m) => {
            return Err(RpcError::mismatch(format!(
                "Mcp-Method header value '{m}' does not match body value '{}'",
                req.method
            )));
        }
        None => return Err(RpcError::mismatch("the Mcp-Method header is missing")),
    }
    if req.method == "tools/call" {
        let body = req.name().unwrap_or_default();
        match headers.name.as_deref() {
            Some(n) if n == body => {}
            Some(n) => {
                return Err(RpcError::mismatch(format!(
                    "Mcp-Name header value '{n}' does not match body value '{body}'"
                )));
            }
            None => return Err(RpcError::mismatch("the Mcp-Name header is missing")),
        }
    }
    Ok(())
}

fn server_info() -> Value {
    json!({ "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") })
}

/// A result response. The current revision adds `resultType` and the
/// server's identity in `_meta`.
pub fn result(era: &Era, id: &Value, mut result: Map<String, Value>) -> Value {
    if *era == Era::Modern {
        result.insert("resultType".into(), json!("complete"));
        let meta = result
            .entry("_meta")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(m) = meta {
            m.insert(META_SERVER_INFO.into(), server_info());
        }
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// An error response (`id` null when the request could not be read).
pub fn error(id: Option<&Value>, e: &RpcError) -> Value {
    let mut err = json!({ "code": e.code, "message": e.message });
    if let Some(d) = &e.data {
        err["data"] = d.clone();
    }
    json!({ "jsonrpc": "2.0", "id": id.cloned().unwrap_or(Value::Null), "error": err })
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

/// `initialize` (handshake revisions): the negotiated version, the tools
/// capability (the list does not change while a client holds it) and the
/// server's identity.
pub fn initialize_result(version: &str, instructions: &str) -> Map<String, Value> {
    object(json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": server_info(),
        "instructions": instructions,
    }))
}

/// `server/discover` (current revision; answered in every era).
pub fn discover_result(instructions: &str) -> Map<String, Value> {
    object(json!({
        "supportedVersions": supported(),
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": server_info(),
        "instructions": instructions,
    }))
}

/// The W3C trace context a request carries in `_meta` (OpenTelemetry).
pub fn traceparent(req: &Request) -> Option<String> {
    req.meta()
        .and_then(|m| m.get("traceparent"))
        .and_then(Value::as_str)
        .map(String::from)
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
