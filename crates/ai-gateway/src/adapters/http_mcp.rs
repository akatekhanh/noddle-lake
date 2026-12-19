//! HTTP of the managed MCP servers (phase 16): one Streamable HTTP endpoint
//! per scope, POST only (GET and DELETE answer 405: no server-initiated
//! stream, no session). Each POST is one JSON-RPC request or notification
//! (202, no body). An `Origin` the gateway's allowlist does not name is
//! refused with 403 (DNS rebinding). Query options of a server URL:
//! `endpoint` (the serving endpoint that governs tool calls) and
//! `warehouse_id` (the SQL warehouse functions and SQL run on).

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::http::bearer;
use crate::application::mcp::{McpError, McpService, Server, ToolCall};
use crate::domain::AiError;
use crate::domain::mcp::protocol::{
    self, Era, Incoming, McpHeaders, Request, RpcError, code, decode_header,
};
use crate::domain::mcp::tools::{Scope, privilege_named};
use lake_query_gateway::adapters::cors::{self, CorsPolicy};
use lake_query_gateway::application::query::UNAVAILABLE_MESSAGE;

pub const MCP_FUNCTIONS: &str = "/api/1.0/ai/mcp/functions/{catalog}/{schema}";
pub const MCP_VECTOR_SEARCH: &str = "/api/1.0/ai/mcp/vector-search/{catalog}/{schema}";
pub const MCP_SQL: &str = "/api/1.0/ai/mcp/sql";
pub const MCP_QA_SPACE: &str = "/api/1.0/ai/mcp/qa-spaces/{space_id}";

#[derive(Clone)]
struct McpState {
    service: Arc<McpService>,
    cors: Arc<CorsPolicy>,
}

/// A server URL's query options.
#[derive(Debug, Default, Deserialize)]
pub struct ServerQuery {
    pub endpoint: Option<String>,
    pub warehouse_id: Option<String>,
}

/// The MCP routes behind the gateway's CORS allowlist.
pub fn mcp_router(service: Arc<McpService>, cors: Arc<CorsPolicy>) -> Router {
    let state = McpState {
        service,
        cors: cors.clone(),
    };
    Router::new()
        .route(MCP_FUNCTIONS, post(functions))
        .route(MCP_VECTOR_SEARCH, post(vector_search))
        .route(MCP_SQL, post(sql))
        .route(MCP_QA_SPACE, post(qa_space))
        .with_state(state)
        .layer(axum::middleware::from_fn_with_state(cors, cors::apply))
}

async fn functions(
    State(s): State<McpState>,
    Path((catalog, schema)): Path<(String, String)>,
    Query(q): Query<ServerQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle(&s, Scope::Functions { catalog, schema }, q, &headers, &body).await
}

async fn vector_search(
    State(s): State<McpState>,
    Path((catalog, schema)): Path<(String, String)>,
    Query(q): Query<ServerQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle(
        &s,
        Scope::VectorSearch { catalog, schema },
        q,
        &headers,
        &body,
    )
    .await
}

async fn sql(
    State(s): State<McpState>,
    Query(q): Query<ServerQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle(&s, Scope::Sql, q, &headers, &body).await
}

async fn qa_space(
    State(s): State<McpState>,
    Path(space_id): Path<String>,
    Query(q): Query<ServerQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match space_id.parse::<Uuid>() {
        Ok(id) => handle(&s, Scope::QaSpace { id }, q, &headers, &body).await,
        Err(_) => reply(
            None,
            Err(RpcError::new(
                code::INVALID_PARAMS,
                "the Q&A space id is not a UUID",
                400,
            )),
        ),
    }
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .and_then(decode_header)
}

fn mcp_headers(headers: &HeaderMap) -> McpHeaders {
    McpHeaders {
        protocol_version: header_text(headers, "mcp-protocol-version"),
        method: header_text(headers, "mcp-method"),
        name: header_text(headers, "mcp-name"),
    }
}

/// A gateway error as a JSON-RPC error: refusals keep their code and name
/// the privilege; an outage's detail goes to the log only.
pub fn rpc_error(e: &AiError) -> RpcError {
    let (code, error_code, http) = match e {
        AiError::Unauthenticated(_) => (code::UNAUTHENTICATED, "UNAUTHENTICATED", 401),
        AiError::PermissionDenied(_) => (code::PERMISSION_DENIED, "PERMISSION_DENIED", 200),
        AiError::Invalid(_) => (code::INVALID_PARAMS, "INVALID_PARAMETER_VALUE", 200),
        AiError::NotFound(_) => (code::NOT_FOUND, "NOT_FOUND", 200),
        AiError::FailedPrecondition(_) => (code::FAILED_PRECONDITION, "FAILED_PRECONDITION", 200),
        AiError::ResourceExhausted(_) | AiError::Limited(..) => {
            (code::RESOURCE_EXHAUSTED, "RESOURCE_EXHAUSTED", 429)
        }
        AiError::Unavailable(_) => (code::UNAVAILABLE, "TEMPORARILY_UNAVAILABLE", 503),
    };
    let message = if let AiError::Unavailable(detail) = e {
        tracing::warn!(%detail, "MCP call failed: dependency unavailable");
        UNAVAILABLE_MESSAGE.to_string()
    } else {
        e.to_string()
    };
    let mut data = json!({ "error_code": error_code });
    if matches!(e, AiError::PermissionDenied(_))
        && let Some(p) = privilege_named(&message)
    {
        data["privilege"] = json!(p);
    }
    let mut out = RpcError::new(code, message, http).with_data(data);
    if let AiError::Limited(_, secs) = e {
        out.retry_after = Some(*secs);
    }
    out
}

fn mcp_error(e: &McpError) -> RpcError {
    match e {
        McpError::UnknownTool(name) => {
            RpcError::new(code::INVALID_PARAMS, format!("Unknown tool: {name}"), 200)
        }
        McpError::Ai(e) => rpc_error(e),
    }
}

/// The HTTP response of one JSON-RPC exchange.
fn reply(
    request: Option<(&Request, &Era)>,
    outcome: Result<Map<String, Value>, RpcError>,
) -> Response {
    let id = request.map(|(r, _)| &r.id);
    let (status, body, retry, auth) = match (outcome, request) {
        (Ok(result), Some((r, era))) => (200, protocol::result(era, &r.id, result), None, false),
        (Ok(_), None) => {
            let e = RpcError::new(code::INTERNAL, "Internal error", 500);
            (500, protocol::error(None, &e), None, false)
        }
        (Err(e), _) => (
            e.http,
            protocol::error(id, &e),
            e.retry_after,
            e.code == code::UNAUTHENTICATED,
        ),
    };
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    let mut response = (status, axum::Json(body)).into_response();
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(secs) = retry {
        h.insert(header::RETRY_AFTER, HeaderValue::from(secs));
    }
    if auth {
        h.insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"lake\""),
        );
    }
    response
}

fn server(scope: Scope, q: ServerQuery) -> Result<Server, RpcError> {
    let warehouse = q
        .warehouse_id
        .filter(|w| !w.is_empty())
        .map(|w| w.parse::<Uuid>())
        .transpose()
        .map_err(|_| RpcError::new(code::INVALID_PARAMS, "warehouse_id is not a UUID", 400))?;
    Ok(Server {
        scope,
        endpoint: q.endpoint.filter(|e| !e.is_empty()),
        warehouse,
    })
}

async fn handle(
    s: &McpState,
    scope: Scope,
    q: ServerQuery,
    headers: &HeaderMap,
    body: &[u8],
) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
        && !s.cors.allows(origin)
    {
        let e = RpcError::new(
            code::INVALID_REQUEST,
            "Forbidden: this Origin may not call the MCP server",
            403,
        );
        return reply(None, Err(e));
    }
    let request = match protocol::parse(body) {
        Ok(Incoming::Request(r)) => r,
        Ok(Incoming::Notification(_)) => return StatusCode::ACCEPTED.into_response(),
        Err(e) => return reply(None, Err(e)),
    };
    let era = match protocol::era(&request, &mcp_headers(headers)) {
        Ok(era) => era,
        Err(e) => return reply(Some((&request, &Era::Modern)), Err(e)),
    };
    let outcome = match server(scope, q) {
        Ok(server) => dispatch(s, &server, &request, &era, headers).await,
        Err(e) => Err(e),
    };
    reply(Some((&request, &era)), outcome)
}

async fn dispatch(
    s: &McpState,
    server: &Server,
    req: &Request,
    era: &Era,
    headers: &HeaderMap,
) -> Result<Map<String, Value>, RpcError> {
    let token = bearer(headers).map_err(|e| rpc_error(&e))?;
    let caller = s.service.caller(&token).await.map_err(|e| rpc_error(&e))?;
    let instructions = server.scope.instructions();
    match req.method.as_str() {
        "initialize" => Ok(protocol::initialize_result(era.version(), &instructions)),
        "server/discover" => Ok(protocol::discover_result(&instructions)),
        "ping" => Ok(Map::new()),
        "tools/list" => {
            let tools = s
                .service
                .list_tools(&caller, server)
                .await
                .map_err(|e| rpc_error(&e))?;
            let mut m = Map::new();
            m.insert(
                "tools".into(),
                Value::Array(tools.iter().map(|t| t.to_json()).collect()),
            );
            Ok(m)
        }
        "tools/call" => {
            let name = req.name().filter(|n| !n.is_empty()).ok_or_else(|| {
                RpcError::new(
                    code::INVALID_PARAMS,
                    "Invalid params: name is required",
                    200,
                )
            })?;
            let args = match req.params.get("arguments") {
                None | Some(Value::Null) => Map::new(),
                Some(Value::Object(a)) => a.clone(),
                Some(_) => {
                    return Err(RpcError::new(
                        code::INVALID_PARAMS,
                        "Invalid params: arguments must be an object",
                        200,
                    ));
                }
            };
            let call = ToolCall {
                name: name.to_string(),
                arguments: args,
                traceparent: protocol::traceparent(req)
                    .or_else(|| super::http::traceparent(headers)),
            };
            s.service
                .call_tool(&caller, server, call)
                .await
                .map(|r| r.to_result())
                .map_err(|e| mcp_error(&e))
        }
        other => Err(RpcError::new(
            code::METHOD_NOT_FOUND,
            format!("Method not found: {other}"),
            if *era == Era::Modern { 404 } else { 200 },
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_are_json_rpc_errors_that_name_the_privilege() {
        let e = rpc_error(&AiError::PermissionDenied(
            "PERMISSION_DENIED: you do not have EXECUTE on function main.s.f.".into(),
        ));
        assert_eq!((e.code, e.http), (code::PERMISSION_DENIED, 200));
        let data = e.data.unwrap();
        assert_eq!(data["error_code"], "PERMISSION_DENIED");
        assert_eq!(data["privilege"], "EXECUTE");
        let limited = rpc_error(&AiError::Limited("RESOURCE_EXHAUSTED: x".into(), 7));
        assert_eq!((limited.http, limited.retry_after), (429, Some(7)));
        let down = rpc_error(&AiError::Unavailable("http://10.0.0.1 refused".into()));
        assert_eq!(down.message, UNAVAILABLE_MESSAGE);
        assert_eq!(rpc_error(&AiError::Unauthenticated("x".into())).http, 401);
        let unknown = mcp_error(&McpError::UnknownTool("nope".into()));
        assert_eq!(
            (unknown.code, unknown.message.as_str()),
            (code::INVALID_PARAMS, "Unknown tool: nope")
        );
    }

    #[test]
    fn server_options_come_from_the_query() {
        let q = ServerQuery {
            endpoint: Some("gov".into()),
            warehouse_id: Some(Uuid::nil().to_string()),
        };
        let s = server(Scope::Sql, q).unwrap();
        assert_eq!(
            (s.endpoint.as_deref(), s.warehouse),
            (Some("gov"), Some(Uuid::nil()))
        );
        let bad = ServerQuery {
            endpoint: None,
            warehouse_id: Some("x".into()),
        };
        assert_eq!(server(Scope::Sql, bad).unwrap_err().http, 400);
    }
}
