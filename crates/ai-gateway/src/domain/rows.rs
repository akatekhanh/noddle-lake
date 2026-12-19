//! Rows of an endpoint's inference tables (phase 13): `<prefix>_payload`,
//! one per request, and `<prefix>_traces`, one per span. The metastore
//! creates both tables with these columns; the writer inserts them by name.
//! Payloads are capped at 1 MiB each, with a truncation flag. Pure.

use serde_json::{Map, Value, json};

use super::otlp::{Source, SpanRow};

/// Most bytes of a request or response kept in the payload table.
pub const MAX_PAYLOAD_BYTES: usize = 1 << 20;

/// One cell of a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(Option<String>),
    Int(Option<i64>),
    Bool(Option<bool>),
    /// A timestamptz, in epoch microseconds.
    TimeUs(i64),
}

/// A row: (column, cell) in table order.
pub type Row = Vec<(&'static str, Cell)>;

/// Which table of the endpoint a row goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableKind {
    Payload,
    Traces,
    /// Review labels (phase 17, `<prefix>_assessments`).
    Assessments,
    /// An evaluation dataset's examples (phase 17).
    Dataset,
}

fn text(s: impl Into<String>) -> Cell {
    Cell::Text(Some(s.into()))
}

fn opt(s: Option<String>) -> Cell {
    Cell::Text(s)
}

/// At most `max` bytes of `s` (cut at a character boundary), and whether
/// anything was cut.
pub fn cap(s: String, max: usize) -> (String, bool) {
    if s.len() <= max {
        return (s, false);
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    (s[..end].to_string(), true)
}

/// A payload as stored text: a JSON string stays as is, a document is
/// serialized, null is NULL.
fn payload_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// One request as the payload table keeps it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PayloadRow {
    pub request_id: String,
    /// Epoch milliseconds the call arrived.
    pub at_ms: i64,
    pub endpoint: String,
    pub served_entity: Option<String>,
    pub fallback_from: Vec<String>,
    pub principal: String,
    pub status: String,
    pub status_code: u16,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub latency_ms: i64,
    /// none, passed, masked, blocked_input or blocked_output.
    pub guardrail: Option<String>,
    pub request: Value,
    pub response: Value,
    pub trace_id: Option<String>,
}

impl PayloadRow {
    /// The row's cells, payloads capped.
    pub fn cells(&self) -> Row {
        let capped = |v: &Value| match payload_text(v) {
            Some(t) => {
                let (t, cut) = cap(t, MAX_PAYLOAD_BYTES);
                (Some(t), cut)
            }
            None => (None, false),
        };
        let (request, cut_in) = capped(&self.request);
        let (response, cut_out) = capped(&self.response);
        let fallback = (!self.fallback_from.is_empty()).then(|| self.fallback_from.join(","));
        vec![
            ("request_id", text(&self.request_id)),
            ("event_time", Cell::TimeUs(self.at_ms.saturating_mul(1_000))),
            ("endpoint", text(&self.endpoint)),
            ("served_entity", opt(self.served_entity.clone())),
            ("fallback_from", opt(fallback)),
            ("principal", text(&self.principal)),
            ("status", text(&self.status)),
            ("status_code", Cell::Int(Some(i64::from(self.status_code)))),
            ("input_tokens", Cell::Int(Some(self.input_tokens))),
            ("output_tokens", Cell::Int(Some(self.output_tokens))),
            ("latency_ms", Cell::Int(Some(self.latency_ms))),
            ("guardrail", opt(self.guardrail.clone())),
            ("request", opt(request)),
            ("response", opt(response)),
            ("truncated", Cell::Bool(Some(cut_in || cut_out))),
            ("trace_id", opt(self.trace_id.clone())),
        ]
    }
}

/// A span's cells in the traces table, linked to `endpoint` and `principal`.
pub fn span_cells(s: &SpanRow, endpoint: &str, principal: Option<&str>) -> Row {
    vec![
        ("trace_id", text(&s.trace_id)),
        ("span_id", text(&s.span_id)),
        ("parent_span_id", opt(s.parent_span_id.clone())),
        ("name", text(&s.name)),
        ("kind", text(s.kind)),
        ("start_time", Cell::TimeUs(s.start_us)),
        ("start_time_us", Cell::Int(Some(s.start_us))),
        ("end_time_us", Cell::Int(Some(s.end_us))),
        ("status", text(s.status)),
        ("status_message", opt(s.status_message.clone())),
        (
            "attributes",
            text(Value::Object(s.attributes.clone()).to_string()),
        ),
        ("events", text(Value::Array(s.events.clone()).to_string())),
        ("service_name", opt(s.service_name.clone())),
        ("source", text(s.source.as_str())),
        ("endpoint", text(endpoint)),
        ("principal", opt(principal.map(String::from))),
    ]
}

/// What the gateway's own span of a request says (OpenTelemetry GenAI
/// semantic conventions plus `lake.*`).
#[derive(Clone, Debug, PartialEq)]
pub struct GatewaySpan {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    /// chat, text_completion or embeddings.
    pub operation: &'static str,
    pub endpoint: String,
    pub provider_model: Option<String>,
    pub served_entity: Option<String>,
    pub fallback_from: Vec<String>,
    pub request_id: String,
    pub status: String,
    pub status_code: u16,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub guardrail: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
}

impl GatewaySpan {
    pub fn row(&self) -> SpanRow {
        let mut a = Map::new();
        a.insert("gen_ai.operation.name".into(), json!(self.operation));
        a.insert("gen_ai.system".into(), json!("openai"));
        a.insert("gen_ai.request.model".into(), json!(self.endpoint));
        if let Some(m) = &self.provider_model {
            a.insert("gen_ai.response.model".into(), json!(m));
        }
        a.insert("gen_ai.usage.input_tokens".into(), json!(self.input_tokens));
        a.insert(
            "gen_ai.usage.output_tokens".into(),
            json!(self.output_tokens),
        );
        a.insert("http.response.status_code".into(), json!(self.status_code));
        a.insert("lake.request_id".into(), json!(self.request_id));
        a.insert("lake.status".into(), json!(self.status));
        if let Some(e) = &self.served_entity {
            a.insert("lake.served_entity".into(), json!(e));
        }
        if !self.fallback_from.is_empty() {
            a.insert("lake.fallback_from".into(), json!(self.fallback_from));
        }
        if let Some(g) = &self.guardrail {
            a.insert("lake.guardrail".into(), json!(g));
        }
        let ok = self.status == "ok";
        SpanRow {
            trace_id: self.trace_id.clone(),
            span_id: self.span_id.clone(),
            parent_span_id: self.parent_span_id.clone(),
            name: format!("{} {}", self.operation, self.endpoint),
            kind: "SERVER",
            start_us: self.start_ms.saturating_mul(1_000),
            end_us: self.end_ms.max(self.start_ms).saturating_mul(1_000),
            status: if ok { "OK" } else { "ERROR" },
            status_message: (!ok).then(|| self.status.clone()),
            attributes: a,
            events: vec![],
            service_name: Some("lake-ai-gateway".into()),
            source: Source::Gateway,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_at_a_character_boundary() {
        assert_eq!(cap("abc".into(), 5), ("abc".into(), false));
        let (s, cut) = cap("aé".into(), 2);
        assert_eq!((s.as_str(), cut), ("a", true));
    }

    // covers("AC-AI13-03")
    #[test]
    fn a_payload_over_one_mebibyte_is_truncated_and_flagged() {
        let row = PayloadRow {
            request_id: "r".into(),
            at_ms: 1_000,
            endpoint: "chat".into(),
            principal: "ann".into(),
            status: "ok".into(),
            status_code: 200,
            request: json!({"messages": [{"content": "x".repeat(MAX_PAYLOAD_BYTES + 10)}]}),
            response: json!("short"),
            ..Default::default()
        };
        let cells = row.cells();
        let get = |name: &str| cells.iter().find(|(c, _)| *c == name).unwrap().1.clone();
        assert_eq!(get("truncated"), Cell::Bool(Some(true)));
        assert_eq!(get("event_time"), Cell::TimeUs(1_000_000));
        let Cell::Text(Some(req)) = get("request") else {
            panic!("request is text")
        };
        assert_eq!(req.len(), MAX_PAYLOAD_BYTES);
        assert_eq!(get("response"), Cell::Text(Some("short".into())));
        assert_eq!(cells.len(), 16);
    }

    #[test]
    fn the_gateway_span_follows_the_gen_ai_conventions() {
        let s = GatewaySpan {
            trace_id: "t".into(),
            span_id: "s".into(),
            parent_span_id: None,
            operation: "chat",
            endpoint: "chat".into(),
            provider_model: Some("gpt-x".into()),
            served_entity: Some("b".into()),
            fallback_from: vec!["a".into()],
            request_id: "r".into(),
            status: "provider_503".into(),
            status_code: 503,
            input_tokens: 3,
            output_tokens: 0,
            guardrail: None,
            start_ms: 10,
            end_ms: 12,
        }
        .row();
        assert_eq!(
            (s.name.as_str(), s.status, s.kind),
            ("chat chat", "ERROR", "SERVER")
        );
        assert_eq!((s.start_us, s.end_us), (10_000, 12_000));
        assert_eq!(s.attributes["lake.fallback_from"], json!(["a"]));
        assert_eq!(s.attributes["gen_ai.usage.input_tokens"], 3);
        assert_eq!(span_cells(&s, "chat", Some("ann")).len(), 16);
    }
}
