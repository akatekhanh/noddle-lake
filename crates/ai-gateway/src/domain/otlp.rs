//! OpenTelemetry spans (phase 13): the OTLP/HTTP JSON trace export a client
//! sends (ExportTraceServiceRequest), flattened into one row per span, and
//! W3C trace context (`traceparent`) for the span the gateway records per
//! request. Pure: no I/O. Ids are lowercase hex (OTLP JSON spells them so).

use serde_json::{Map, Value, json};

/// Most spans one export may carry; the rest are rejected and counted.
pub const MAX_SPANS: usize = 5_000;
/// Most bytes of a span's attributes or events (as JSON) kept.
pub const MAX_ATTR_BYTES: usize = 64 * 1024;
const MAX_NAME_CHARS: usize = 1_000;

/// Who recorded a span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The AI gateway, one span per request it serves.
    Gateway,
    /// A client's OTLP export.
    Client,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Gateway => "gateway",
            Source::Client => "client",
        }
    }
}

/// One span as a row of the traces table.
#[derive(Clone, Debug, PartialEq)]
pub struct SpanRow {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub name: String,
    /// UNSPECIFIED, INTERNAL, SERVER, CLIENT, PRODUCER or CONSUMER.
    pub kind: &'static str,
    pub start_us: i64,
    pub end_us: i64,
    /// UNSET, OK or ERROR.
    pub status: &'static str,
    pub status_message: Option<String>,
    /// Attribute key to JSON value.
    pub attributes: Map<String, Value>,
    pub events: Vec<Value>,
    pub service_name: Option<String>,
    pub source: Source,
}

/// The spans of an export and how many were rejected (bad ids or times,
/// or past MAX_SPANS).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Export {
    pub spans: Vec<SpanRow>,
    pub rejected: usize,
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit()) && s.bytes().any(|b| b != b'0')
}

/// A trace id (32 hex), lowercased; None when malformed or all zero.
pub fn trace_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_lowercase();
    is_hex(&id, 32).then_some(id)
}

/// A span id (16 hex), lowercased; None when malformed or all zero.
pub fn span_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_lowercase();
    is_hex(&id, 16).then_some(id)
}

/// The trace and parent span of a W3C `traceparent` header
/// (`00-<trace>-<span>-<flags>`).
pub fn traceparent(header: &str) -> Option<(String, String)> {
    let mut parts = header.trim().split('-');
    let (version, trace, span, flags) =
        (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if version.len() != 2 || version == "ff" || flags.len() != 2 {
        return None;
    }
    Some((trace_id(trace)?, span_id(span)?))
}

/// An OTLP AnyValue as plain JSON.
fn any_value(v: &Value) -> Value {
    let Some(obj) = v.as_object() else {
        return Value::Null;
    };
    if let Some(s) = obj.get("stringValue") {
        return s.clone();
    }
    if let Some(b) = obj.get("boolValue") {
        return b.clone();
    }
    if let Some(i) = obj.get("intValue") {
        // int64 travels as a string in OTLP JSON.
        return match i {
            Value::String(s) => s.parse::<i64>().map_or_else(|_| i.clone(), Value::from),
            other => other.clone(),
        };
    }
    if let Some(d) = obj.get("doubleValue") {
        return d.clone();
    }
    if let Some(a) = obj.get("arrayValue") {
        let items = a["values"]
            .as_array()
            .map(|v| v.iter().map(any_value).collect());
        return Value::Array(items.unwrap_or_default());
    }
    if let Some(kv) = obj.get("kvlistValue") {
        return Value::Object(attributes(&kv["values"]));
    }
    obj.get("bytesValue").cloned().unwrap_or(Value::Null)
}

/// An OTLP KeyValue list as a JSON object.
pub fn attributes(list: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for kv in list.as_array().into_iter().flatten() {
        if let Some(key) = kv["key"].as_str() {
            out.insert(key.to_string(), any_value(&kv["value"]));
        }
    }
    out
}

/// Nanoseconds (a string or a number) as microseconds.
fn micros(v: &Value) -> Option<i64> {
    let nanos = match v {
        Value::String(s) => s.parse::<i128>().ok()?,
        Value::Number(n) => i128::from(n.as_i64()?),
        _ => return None,
    };
    i64::try_from(nanos / 1_000).ok().filter(|us| *us > 0)
}

fn kind(v: &Value) -> &'static str {
    let code = match v {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(s) => match s.as_str() {
            "SPAN_KIND_INTERNAL" => 1,
            "SPAN_KIND_SERVER" => 2,
            "SPAN_KIND_CLIENT" => 3,
            "SPAN_KIND_PRODUCER" => 4,
            "SPAN_KIND_CONSUMER" => 5,
            _ => 0,
        },
        _ => 0,
    };
    [
        "UNSPECIFIED",
        "INTERNAL",
        "SERVER",
        "CLIENT",
        "PRODUCER",
        "CONSUMER",
    ]
    .get(usize::try_from(code).unwrap_or(0))
    .copied()
    .unwrap_or("UNSPECIFIED")
}

fn status(v: &Value) -> &'static str {
    match &v["code"] {
        Value::Number(n) if n.as_i64() == Some(1) => "OK",
        Value::Number(n) if n.as_i64() == Some(2) => "ERROR",
        Value::String(s) if s == "STATUS_CODE_OK" => "OK",
        Value::String(s) if s == "STATUS_CODE_ERROR" => "ERROR",
        _ => "UNSET",
    }
}

/// At most `max` characters of `s`.
pub fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Attributes kept whole when small, else replaced by a marker.
fn bounded(attrs: Map<String, Value>) -> Map<String, Value> {
    if Value::Object(attrs.clone()).to_string().len() <= MAX_ATTR_BYTES {
        return attrs;
    }
    let mut out = Map::new();
    out.insert("lake.attributes_truncated".into(), Value::Bool(true));
    out
}

fn span(raw: &Value, service: Option<&String>) -> Option<SpanRow> {
    let start_us = micros(&raw["startTimeUnixNano"])?;
    let end_us = micros(&raw["endTimeUnixNano"])
        .unwrap_or(start_us)
        .max(start_us);
    let parent = raw["parentSpanId"]
        .as_str()
        .filter(|p| !p.is_empty())
        .and_then(span_id);
    let events: Vec<Value> = raw["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            json!({"name": e["name"], "time_us": micros(&e["timeUnixNano"]),
                   "attributes": attributes(&e["attributes"])})
        })
        .collect();
    let events = if Value::Array(events.clone()).to_string().len() <= MAX_ATTR_BYTES {
        events
    } else {
        vec![json!({"name": "lake.events_truncated"})]
    };
    Some(SpanRow {
        trace_id: trace_id(raw["traceId"].as_str()?)?,
        span_id: span_id(raw["spanId"].as_str()?)?,
        parent_span_id: parent,
        name: clip(raw["name"].as_str().unwrap_or("span"), MAX_NAME_CHARS),
        kind: kind(&raw["kind"]),
        start_us,
        end_us,
        status: status(&raw["status"]),
        status_message: raw["status"]["message"]
            .as_str()
            .filter(|m| !m.is_empty())
            .map(|m| clip(m, MAX_NAME_CHARS)),
        attributes: bounded(attributes(&raw["attributes"])),
        events,
        service_name: service.cloned(),
        source: Source::Client,
    })
}

/// The spans of an OTLP/HTTP JSON export; None when it is not one.
pub fn parse_export(body: &Value) -> Option<Export> {
    let resources = body.get("resourceSpans")?.as_array()?;
    let mut out = Export::default();
    for rs in resources {
        let resource = attributes(&rs["resource"]["attributes"]);
        let service = resource
            .get("service.name")
            .and_then(Value::as_str)
            .map(String::from);
        for ss in rs["scopeSpans"].as_array().into_iter().flatten() {
            for raw in ss["spans"].as_array().into_iter().flatten() {
                if out.spans.len() >= MAX_SPANS {
                    out.rejected += 1;
                    continue;
                }
                match span(raw, service.as_ref()) {
                    Some(s) => out.spans.push(s),
                    None => out.rejected += 1,
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE: &str = "5B8EFFF798038103D269B633813FC60C";
    const SPAN: &str = "EEE19B7EC3C1B174";

    fn export() -> Value {
        json!({"resourceSpans": [{
            "resource": {"attributes": [{"key": "service.name", "value": {"stringValue": "rag-app"}}]},
            "scopeSpans": [{"scope": {"name": "opentelemetry.instrumentation.openai"}, "spans": [
                {"traceId": TRACE, "spanId": SPAN, "parentSpanId": "",
                 "name": "chat gpt-test", "kind": 3,
                 "startTimeUnixNano": "1544712660000000000", "endTimeUnixNano": "1544712661500000000",
                 "attributes": [
                    {"key": "gen_ai.operation.name", "value": {"stringValue": "chat"}},
                    {"key": "gen_ai.usage.input_tokens", "value": {"intValue": "12"}},
                    {"key": "gen_ai.request.temperature", "value": {"doubleValue": 0.2}},
                    {"key": "gen_ai.response.finish_reasons", "value": {"arrayValue": {"values": [{"stringValue": "stop"}]}}}
                 ],
                 "events": [{"name": "gen_ai.user.message", "timeUnixNano": "1544712660100000000",
                             "attributes": [{"key": "content", "value": {"stringValue": "hi"}}]}],
                 "status": {"code": 2, "message": "boom"}},
                {"traceId": TRACE, "spanId": "0000000000000000", "name": "bad",
                 "startTimeUnixNano": "1"},
                {"traceId": TRACE, "spanId": "aaaaaaaaaaaaaaaa", "parentSpanId": SPAN, "name": "retrieve",
                 "kind": "SPAN_KIND_INTERNAL", "startTimeUnixNano": 1544712660200000000_i64,
                 "endTimeUnixNano": "1544712660100000000", "status": {"code": "STATUS_CODE_OK"}}
            ]}]
        }]})
    }

    // covers("AC-AI13-04")
    #[test]
    fn an_export_becomes_one_row_per_valid_span() {
        let e = parse_export(&export()).unwrap();
        assert_eq!((e.spans.len(), e.rejected), (2, 1));
        let root = &e.spans[0];
        assert_eq!(root.trace_id, TRACE.to_ascii_lowercase());
        assert_eq!(root.parent_span_id, None);
        assert_eq!((root.kind, root.status), ("CLIENT", "ERROR"));
        assert_eq!(root.end_us - root.start_us, 1_500_000);
        assert_eq!(root.attributes["gen_ai.usage.input_tokens"], 12);
        assert_eq!(
            root.attributes["gen_ai.response.finish_reasons"],
            json!(["stop"])
        );
        assert_eq!(root.events[0]["attributes"]["content"], "hi");
        assert_eq!(root.service_name.as_deref(), Some("rag-app"));
        let child = &e.spans[1];
        assert_eq!(
            child.parent_span_id.as_deref(),
            Some(&*SPAN.to_ascii_lowercase())
        );
        assert_eq!((child.kind, child.status), ("INTERNAL", "OK"));
        assert_eq!(
            child.end_us, child.start_us,
            "an end before the start is clamped"
        );
        assert!(parse_export(&json!({"resource": {}})).is_none());
    }

    #[test]
    fn traceparent_names_the_trace_and_parent() {
        let (t, s) =
            traceparent("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01").unwrap();
        assert_eq!(t, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(s, "00f067aa0ba902b7");
        assert!(traceparent("00-00000000000000000000000000000000-00f067aa0ba902b7-01").is_none());
        assert!(traceparent("ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01").is_none());
        assert!(traceparent("garbage").is_none());
    }
}
