//! What governs MCP calls (phase 13's machinery, applied to tools):
//!
//! - every request: a per-caller call limit of this gateway (in memory,
//!   McpSettings.calls_per_minute), refused with 429 and Retry-After;
//! - tools/call of a server URL naming a serving endpoint (`?endpoint=`):
//!   CAN_QUERY on it, its rate limits (calls; tool calls use no tokens),
//!   its guardrails on the arguments and the result, its usage (counts, the
//!   tool as the served entity `mcp:<scope>/<tool>`), a row in its payload
//!   table (arguments and a summary of the result - never row values) and
//!   the call's span (`execute_tool <tool>`, gen_ai.tool.name) in its
//!   traces table;
//! - every tools/call is logged (principal, scope, tool, status, latency;
//!   never arguments or results).

use serde_json::{Value, json};
use uuid::Uuid;

use super::{Caller, McpError, McpService, Server};
use crate::application::limiter::{Caller as Bucket, LIMITED};
use crate::domain::AiError;
use crate::domain::config::{Guardrails, LimitKey, RateLimit};
use crate::domain::guardrails::Blocked;
use crate::domain::mcp::results::{ToolResult, guard_arguments, guard_result};
use crate::domain::otlp::{SpanRow, traceparent as parse_traceparent};
use crate::domain::rows::{GatewaySpan, PayloadRow, TableKind, span_cells};
use crate::ports::{EndpointSession, LakeRow, UsageReport};

const BASELINE_LIMITED: &str =
    "RESOURCE_EXHAUSTED: your MCP call rate on this AI gateway is reached; retry later.";
const NO_ENDPOINT: &str = "FAILED_PRECONDITION: this AI gateway governs MCP tool calls through a serving endpoint; add ?endpoint=<serving endpoint> to the server URL.";

/// One tools/call under governance.
pub(super) struct Governed {
    session: Option<EndpointSession>,
    tool: String,
    scope: String,
    request_id: Uuid,
    started: i64,
    trace_id: String,
    span_id: String,
    parent: Option<String>,
    /// none / passed / masked (or blocked_*), with guardrails.
    guardrail: Option<String>,
    /// What the payload table keeps of the result.
    pub(super) response: Value,
}

impl Governed {
    fn rails(&self) -> Option<Guardrails> {
        self.session
            .as_ref()
            .and_then(|s| s.config.guardrails.clone())
            .filter(Guardrails::is_active)
    }

    /// The input guardrails over the arguments (masked in place).
    pub(super) fn guard_input(
        &mut self,
        args: &mut serde_json::Map<String, Value>,
    ) -> Result<(), Blocked> {
        let Some(g) = self.rails() else {
            return Ok(());
        };
        match guard_arguments(&g, args) {
            Ok(masked) => {
                self.guardrail = Some(if masked { "masked" } else { "passed" }.into());
                Ok(())
            }
            Err(b) => {
                self.guardrail = Some("blocked_input".into());
                Err(b)
            }
        }
    }

    /// The output guardrails over the result (masked in place).
    pub(super) fn guard_output(&mut self, result: &mut ToolResult) -> Result<(), Blocked> {
        let Some(g) = self.rails() else {
            return Ok(());
        };
        match guard_result(&g, result) {
            Ok(true) => {
                self.guardrail = Some("masked".into());
                Ok(())
            }
            Ok(false) => Ok(()),
            Err(b) => {
                self.guardrail = Some("blocked_output".into());
                Err(b)
            }
        }
    }
}

/// The status a refused or failed call is recorded with.
pub(super) fn status_of(e: &McpError) -> &'static str {
    match e {
        McpError::UnknownTool(_) => "unknown_tool",
        McpError::Ai(e) => match e {
            AiError::Unauthenticated(_) => "unauthenticated",
            AiError::PermissionDenied(_) => "permission_denied",
            AiError::Invalid(_) => "invalid",
            AiError::NotFound(_) => "not_found",
            AiError::FailedPrecondition(_) => "failed_precondition",
            AiError::ResourceExhausted(_) | AiError::Limited(..) => "rate_limited",
            AiError::Unavailable(_) => "unavailable",
        },
    }
}

/// The HTTP-like code a status is recorded with in the payload table.
fn status_code(status: &str) -> u16 {
    match status {
        "ok" => 200,
        "tool_error" | "invalid" | "unknown_tool" | "failed_precondition" => 400,
        "unauthenticated" => 401,
        "permission_denied" | "guardrail_blocked" => 403,
        "not_found" => 404,
        "rate_limited" => 429,
        "unavailable" => 503,
        _ => 500,
    }
}

fn random_hex() -> String {
    Uuid::new_v4().simple().to_string()
}

impl McpService {
    /// The gateway's own per-caller limit.
    pub(super) fn baseline(&self, caller: &Caller) -> Result<(), AiError> {
        let limits = [RateLimit {
            key: LimitKey::Principal,
            principal: None,
            calls: Some(self.deps.settings.calls_per_minute.max(1)),
            tokens: None,
        }];
        let principal = caller.claims.sub.to_string();
        let bucket = Bucket {
            principal: &principal,
            groups: &[],
        };
        self.limiter
            .admit(Uuid::nil(), bucket, &limits, (self.deps.clock)())
            .map_err(|secs| AiError::Limited(BASELINE_LIMITED.into(), secs))
    }

    /// Admit a tools/call: the governing endpoint (CAN_QUERY, its limits).
    pub(super) async fn govern(
        &self,
        caller: &Caller,
        server: &Server,
        tool: &str,
        traceparent: Option<&str>,
    ) -> Result<Governed, AiError> {
        let d = &self.deps;
        let started = (d.clock)();
        let (trace_id, parent) = match traceparent.and_then(parse_traceparent) {
            Some((t, p)) => (t, Some(p)),
            None => (random_hex(), None),
        };
        let mut governed = Governed {
            session: None,
            tool: tool.to_string(),
            scope: server.scope.label(),
            request_id: Uuid::new_v4(),
            started,
            trace_id,
            span_id: random_hex()[..16].to_string(),
            parent,
            guardrail: None,
            response: Value::Null,
        };
        let Some(name) = &server.endpoint else {
            if d.settings.require_endpoint {
                return Err(AiError::FailedPrecondition(NO_ENDPOINT.into()));
            }
            return Ok(governed);
        };
        let session = d.control.endpoint_session(&caller.token, name).await?;
        let store = d.gate.store(&caller.claims)?;
        let object = format!("serving_endpoint:{}", session.endpoint_id);
        let allowed = d
            .authorizer
            .holds(
                store,
                (caller.claims.sub, caller.claims.ws),
                "can_query",
                &object,
            )
            .await
            .map_err(|e| AiError::Unavailable(e.to_string()))?;
        if !allowed {
            return Err(AiError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have CAN_QUERY on serving endpoint {name}, which governs this MCP server."
            )));
        }
        let bucket = Bucket {
            principal: &session.principal,
            groups: &session.groups,
        };
        let admitted = self.limiter.admit(
            session.endpoint_id,
            bucket,
            &session.config.rate_limits,
            started,
        );
        governed.session = Some(session);
        if let Err(secs) = admitted {
            self.finish(caller, &governed, "rate_limited", Value::Null);
            return Err(AiError::Limited(LIMITED.into(), secs));
        }
        Ok(governed)
    }

    /// Log the call and, with a governing endpoint, report its usage and
    /// queue its payload row and span (never waits, never fails the call).
    pub(super) fn finish(&self, caller: &Caller, g: &Governed, status: &str, arguments: Value) {
        let now = (self.deps.clock)();
        let end = Ended {
            status,
            code: status_code(status),
            entity: format!("mcp:{}/{}", g.scope, g.tool),
            latency_ms: (now - g.started).max(0),
            now,
        };
        let endpoint = g.session.as_ref().map(|s| s.name.as_str());
        tracing::info!(
            target: "lake_ai_gateway::mcp",
            principal = %caller.claims.sub,
            workspace = %caller.claims.ws,
            scope = %g.scope,
            tool = %g.tool,
            status,
            latency_ms = end.latency_ms,
            endpoint = endpoint.unwrap_or("-"),
            "MCP tool call"
        );
        let Some(session) = &g.session else {
            return;
        };
        if session.config.usage_tracking {
            self.report(caller, g, &end);
        }
        let Some(target) = &session.inference else {
            return;
        };
        if let Some(table) = &target.payload_table {
            self.deps.rows.push(LakeRow {
                table: table.clone(),
                kind: TableKind::Payload,
                token: target.catalog_token.clone(),
                cells: payload_row(session, g, &end, arguments).cells(),
            });
        }
        if let Some(table) = &target.traces_table {
            let span = span_row(session, g, &end);
            self.deps.rows.push(LakeRow {
                table: table.clone(),
                kind: TableKind::Traces,
                token: target.catalog_token.clone(),
                cells: span_cells(&span, &session.name, Some(&session.principal)),
            });
        }
    }

    /// Usage counts to the control plane, in the background.
    fn report(&self, caller: &Caller, g: &Governed, end: &Ended<'_>) {
        let Some(session) = &g.session else {
            return;
        };
        let report = UsageReport {
            endpoint: session.name.clone(),
            request_id: g.request_id,
            served_entity: Some(end.entity.clone()),
            at: g.started,
            input_tokens: 0,
            output_tokens: 0,
            latency_ms: end.latency_ms,
            status: end.status.to_string(),
        };
        let control = self.deps.control.clone();
        let token = caller.token.clone();
        tokio::spawn(async move {
            if let Err(e) = control.report_usage(&token, &report).await {
                tracing::warn!(endpoint = %report.endpoint, "MCP usage report failed: {e}");
            }
        });
    }
}

/// How a governed call ended.
struct Ended<'a> {
    status: &'a str,
    code: u16,
    /// The tool as a served entity (`mcp:<scope>/<tool>`).
    entity: String,
    latency_ms: i64,
    now: i64,
}

/// The payload table's row: the arguments and a summary of the result.
fn payload_row(
    session: &EndpointSession,
    g: &Governed,
    end: &Ended<'_>,
    arguments: Value,
) -> PayloadRow {
    PayloadRow {
        request_id: g.request_id.to_string(),
        at_ms: g.started,
        endpoint: session.name.clone(),
        served_entity: Some(end.entity.clone()),
        fallback_from: vec![],
        principal: session.principal.clone(),
        status: end.status.to_string(),
        status_code: end.code,
        input_tokens: 0,
        output_tokens: 0,
        latency_ms: end.latency_ms,
        guardrail: g.guardrail.clone(),
        request: json!({ "mcp": { "scope": g.scope, "tool": g.tool }, "arguments": arguments }),
        response: g.response.clone(),
        trace_id: Some(g.trace_id.clone()),
    }
}

/// The call's span (OpenTelemetry GenAI `execute_tool`).
fn span_row(session: &EndpointSession, g: &Governed, end: &Ended<'_>) -> SpanRow {
    let mut span = GatewaySpan {
        trace_id: g.trace_id.clone(),
        span_id: g.span_id.clone(),
        parent_span_id: g.parent.clone(),
        operation: "execute_tool",
        endpoint: session.name.clone(),
        provider_model: None,
        served_entity: Some(end.entity.clone()),
        fallback_from: vec![],
        request_id: g.request_id.to_string(),
        status: end.status.to_string(),
        status_code: end.code,
        input_tokens: 0,
        output_tokens: 0,
        guardrail: g.guardrail.clone(),
        start_ms: g.started,
        end_ms: end.now,
    }
    .row();
    span.name = format!("execute_tool {}", g.tool);
    let a = &mut span.attributes;
    a.remove("gen_ai.system");
    a.remove("gen_ai.request.model");
    a.insert("gen_ai.tool.name".into(), json!(g.tool));
    a.insert("mcp.method.name".into(), json!("tools/call"));
    a.insert("lake.mcp.scope".into(), json!(g.scope));
    a.insert("lake.endpoint".into(), json!(session.name));
    span
}
