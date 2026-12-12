//! ai.gateway_requests (business-spec system_catalog, M2): the AI gateway
//! of this data plane keeps the calls of payload-logging endpoints as JSON
//! lines (`<dir>/<workspace>/<yyyy-mm-dd>.jsonl`); the agent turns them into
//! the table's rows. The control plane only cues the export with call ids
//! and their workspaces - it never sees a payload. Pure: no file access.
//!
//! M2: errors never carry a payload, a principal or a line.

use std::collections::BTreeSet;

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// The system table this module writes (`<schema>.<table>` in `system`).
pub const GATEWAY_TABLE: &str = "ai.gateway_requests";
/// Payload-log lines per MERGE (payloads make statements large).
pub const SPOOL_BATCH: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GatewayLogError {
    #[error("an ai.gateway_requests cue must be a JSON array of objects with a workspace_id")]
    BadCue,
}

/// The workspaces an export cue names (its rows_json: request ids with
/// their workspace ids, never a payload).
pub fn cued_workspaces(rows_json: &str) -> Result<BTreeSet<Uuid>, GatewayLogError> {
    let rows: Vec<Value> = serde_json::from_str(rows_json).map_err(|_| GatewayLogError::BadCue)?;
    rows.iter()
        .map(|r| {
            r.get("workspace_id")
                .and_then(Value::as_str)
                .and_then(|w| Uuid::parse_str(w).ok())
                .ok_or(GatewayLogError::BadCue)
        })
        .collect()
}

fn text(v: &Value, key: &str) -> Value {
    v.get(key)
        .and_then(Value::as_str)
        .map_or(Value::Null, |s| Value::String(s.to_string()))
}

fn number(v: &Value, key: &str) -> Value {
    v.get(key)
        .and_then(Value::as_i64)
        .map_or(Value::Null, Value::from)
}

/// A payload document as stored text (JSON), or NULL when there is none.
fn document(v: &Value, key: &str) -> Value {
    match v.get(key) {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(s)) => Value::String(s.clone()),
        Some(other) => Value::String(other.to_string()),
    }
}

/// One payload-log line of `workspace` as a table row keyed by column
/// name; None when the line is not a complete record of that workspace.
pub fn table_row(line: &str, workspace: Uuid) -> Option<Value> {
    let v: Value = serde_json::from_str(line).ok()?;
    let request_id = Uuid::parse_str(v.get("request_id")?.as_str()?).ok()?;
    let ws = Uuid::parse_str(v.get("workspace_id")?.as_str()?).ok()?;
    if ws != workspace {
        return None;
    }
    let at = DateTime::<Utc>::from_timestamp_millis(v.get("at")?.as_i64()?)?;
    let status_code = v
        .get("status_code")
        .and_then(Value::as_i64)
        .filter(|c| (100..=599).contains(c));
    let pairs = [
        ("request_id", json!(request_id.to_string())),
        (
            "event_time",
            json!(at.to_rfc3339_opts(SecondsFormat::Micros, true)),
        ),
        ("account_id", text(&v, "account_id")),
        ("workspace_id", json!(ws.to_string())),
        ("endpoint", text(&v, "endpoint")),
        ("served_entity", text(&v, "served_entity")),
        ("principal", text(&v, "principal")),
        ("status_code", status_code.map_or(Value::Null, Value::from)),
        ("input_tokens", number(&v, "input_tokens")),
        ("output_tokens", number(&v, "output_tokens")),
        ("latency_ms", number(&v, "latency_ms")),
        ("request", document(&v, "request")),
        ("response", document(&v, "response")),
    ];
    let row: Map<String, Value> = pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    Some(Value::Object(row))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WS: &str = "6f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";

    fn line(ws: &str) -> String {
        json!({
            "request_id": "0d6a6f5e-0f0b-4a51-8f43-2b1a1e9c7d10",
            "account_id": "a1b2c3d4-0000-4000-8000-000000000001",
            "workspace_id": ws,
            "endpoint": "chat", "principal": "carol", "served_entity": "main",
            "at": 1_765_000_000_000_i64, "status": "ok", "status_code": 200,
            "input_tokens": 3, "output_tokens": 4, "latency_ms": 50,
            "request": {"messages": [{"role": "user", "content": "hi"}]},
            "response": null,
        })
        .to_string()
    }

    #[test]
    fn a_log_line_becomes_a_row_of_every_column() {
        let ws = Uuid::parse_str(WS).unwrap();
        let row = table_row(&line(WS), ws).unwrap();
        let obj = row.as_object().unwrap();
        assert_eq!(obj.len(), 13);
        assert_eq!(obj["status_code"], 200);
        assert_eq!(obj["event_time"], "2025-12-06T05:46:40.000000Z");
        assert!(obj["request"].as_str().unwrap().contains("\"hi\""));
        assert!(obj["response"].is_null());
    }

    #[test]
    fn lines_of_another_workspace_or_incomplete_are_skipped() {
        let ws = Uuid::parse_str(WS).unwrap();
        let other = "7f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";
        assert!(table_row(&line(other), ws).is_none());
        assert!(table_row("{\"request_id\": \"x\"}", ws).is_none());
        assert!(table_row("not json", ws).is_none());
    }

    #[test]
    fn cues_name_their_workspaces() {
        let cue = format!(r#"[{{"request_id": "r", "workspace_id": "{WS}"}}]"#);
        let set = cued_workspaces(&cue).unwrap();
        assert_eq!(set.len(), 1);
        assert!(cued_workspaces(r#"[{"request_id": "r"}]"#).is_err());
        assert!(cued_workspaces("{}").is_err());
    }
}
