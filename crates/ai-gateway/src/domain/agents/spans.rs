//! The spans of one agent run (phase 17, AC-AI17-03): the gateway's span
//! for the call (`invoke_agent <endpoint>`, written by `finish`) is the
//! root; under it one `chat <endpoint>` span per model turn, one
//! `execute_tool <tool>` span per tool call and a `respond <endpoint>` span
//! that keeps the request and the answer for the review app. A tool's
//! result is summarized (bytes, error), never stored. OpenTelemetry GenAI
//! conventions plus `lake.*`. Pure.

use serde_json::{Map, Value, json};

use super::super::otlp::{Source, SpanRow};
use super::capped;

/// Most bytes of the request and the answer the respond span keeps.
pub const MAX_REQUEST_ATTR: usize = 8 * 1024;
pub const MAX_RESPONSE_ATTR: usize = 16 * 1024;

/// Where a span sits: the run's trace, its own id and its parent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpanAt {
    pub trace_id: String,
    pub span_id: String,
    pub parent: String,
}

impl SpanAt {
    /// The W3C traceparent that makes a downstream call this span's child.
    pub fn traceparent(&self) -> String {
        format!("00-{}-{}-01", self.trace_id, self.span_id)
    }
}

/// Epoch ms start and end.
pub type Window = (i64, i64);

fn row(
    at: &SpanAt,
    (name, kind): (String, &'static str),
    (start, end): Window,
    ok: Result<(), String>,
    attributes: Map<String, Value>,
) -> SpanRow {
    SpanRow {
        trace_id: at.trace_id.clone(),
        span_id: at.span_id.clone(),
        parent_span_id: Some(at.parent.clone()),
        name,
        kind,
        start_us: start.saturating_mul(1_000),
        end_us: end.max(start).saturating_mul(1_000),
        status: if ok.is_ok() { "OK" } else { "ERROR" },
        status_message: ok.err(),
        attributes,
        events: vec![],
        service_name: Some("lake-ai-gateway".into()),
        source: Source::Gateway,
    }
}

/// One model turn: the chat endpoint, the step, tokens and tool calls asked.
pub struct TurnSpan<'a> {
    pub chat_endpoint: &'a str,
    pub step: u32,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub tool_calls: u32,
    pub outcome: Result<(), String>,
}

pub fn turn(at: &SpanAt, t: TurnSpan<'_>, window: Window) -> SpanRow {
    let mut a = Map::new();
    a.insert("gen_ai.operation.name".into(), json!("chat"));
    a.insert("gen_ai.request.model".into(), json!(t.chat_endpoint));
    a.insert("gen_ai.usage.input_tokens".into(), json!(t.input_tokens));
    a.insert("gen_ai.usage.output_tokens".into(), json!(t.output_tokens));
    a.insert("lake.agent.step".into(), json!(t.step));
    a.insert("lake.agent.tool_calls".into(), json!(t.tool_calls));
    row(
        at,
        (format!("chat {}", t.chat_endpoint), "CLIENT"),
        window,
        t.outcome,
        a,
    )
}

/// One tool call: which tool, its call id, its server and a summary.
pub struct ToolSpan<'a> {
    pub tool: &'a str,
    pub call_id: &'a str,
    pub server: &'a str,
    pub step: u32,
    pub result_bytes: usize,
    pub is_error: bool,
}

pub fn tool(at: &SpanAt, t: ToolSpan<'_>, window: Window) -> SpanRow {
    let mut a = Map::new();
    a.insert("gen_ai.operation.name".into(), json!("execute_tool"));
    a.insert("gen_ai.tool.name".into(), json!(t.tool));
    a.insert("gen_ai.tool.call.id".into(), json!(t.call_id));
    a.insert("lake.agent.step".into(), json!(t.step));
    a.insert("lake.tool.server".into(), json!(t.server));
    a.insert("lake.tool.result_bytes".into(), json!(t.result_bytes));
    a.insert("lake.tool.is_error".into(), json!(t.is_error));
    let ok = if t.is_error {
        Err("tool_error".to_string())
    } else {
        Ok(())
    };
    row(
        at,
        (format!("execute_tool {}", t.tool), "INTERNAL"),
        window,
        ok,
        a,
    )
}

/// The run's request and answer (the review app reads them here).
pub struct RespondSpan<'a> {
    pub endpoint: &'a str,
    pub request: &'a str,
    pub response: &'a str,
    pub finish_reason: &'a str,
    pub steps: usize,
    pub outcome: Result<(), String>,
}

pub fn respond(at: &SpanAt, r: RespondSpan<'_>, window: Window) -> SpanRow {
    let mut a = Map::new();
    a.insert("gen_ai.operation.name".into(), json!("invoke_agent"));
    a.insert(
        "lake.agent.request".into(),
        json!(capped(r.request, MAX_REQUEST_ATTR)),
    );
    a.insert(
        "lake.agent.response".into(),
        json!(capped(r.response, MAX_RESPONSE_ATTR)),
    );
    a.insert("lake.agent.finish_reason".into(), json!(r.finish_reason));
    a.insert("lake.agent.steps".into(), json!(r.steps));
    row(
        at,
        (format!("respond {}", r.endpoint), "INTERNAL"),
        window,
        r.outcome,
        a,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> SpanAt {
        SpanAt {
            trace_id: "4bf92f3577b34da6a3ce929d0e0e4736".into(),
            span_id: "00f067aa0ba902b7".into(),
            parent: "a3ce929d0e0e4736".into(),
        }
    }

    // covers("AC-AI17-03")
    #[test]
    fn turn_and_tool_spans_are_children_of_the_run() {
        let a = at();
        assert_eq!(
            a.traceparent(),
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"
        );
        let t = turn(
            &a,
            TurnSpan {
                chat_endpoint: "chat",
                step: 1,
                input_tokens: 5,
                output_tokens: 2,
                tool_calls: 1,
                outcome: Ok(()),
            },
            (10, 12),
        );
        assert_eq!(
            (t.name.as_str(), t.kind, t.status),
            ("chat chat", "CLIENT", "OK")
        );
        assert_eq!(t.parent_span_id.as_deref(), Some("a3ce929d0e0e4736"));
        let x = tool(
            &a,
            ToolSpan {
                tool: "revenue",
                call_id: "c1",
                server: "functions/main/sales",
                step: 1,
                result_bytes: 42,
                is_error: true,
            },
            (12, 11),
        );
        assert_eq!(x.status, "ERROR");
        assert_eq!(x.end_us, 12_000);
        assert_eq!(x.attributes["gen_ai.tool.name"], "revenue");
        assert!(!x.attributes.contains_key("lake.tool.result"));
        let long = "y".repeat(MAX_RESPONSE_ATTR + 5);
        let r = respond(
            &a,
            RespondSpan {
                endpoint: "agent",
                request: "q",
                response: &long,
                finish_reason: "stop",
                steps: 3,
                outcome: Ok(()),
            },
            (1, 2),
        );
        assert_eq!(
            r.attributes["lake.agent.response"].as_str().unwrap().len(),
            MAX_RESPONSE_ATTR
        );
        assert_eq!(r.name, "respond agent");
    }
}
