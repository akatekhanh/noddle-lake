//! query.history (business-spec system_catalog, insights; M2): the query
//! gateway of this data plane logs every finished warehouse statement, its
//! text included, as one JSON line (`<dir>/statements-<yyyy-mm-dd>.jsonl`,
//! the gateway's StatementRecord); the agent turns the cued statements into
//! the table's rows. The control plane cues the export with statement ids,
//! workspaces and start times only - it never sees a statement's text.
//! Pure: no file access.
//!
//! M2: errors never carry a statement text, a principal or a line.

use std::collections::BTreeMap;

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// The system table this module writes (`<schema>.<table>` in `system`).
pub const HISTORY_TABLE: &str = "query.history";

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HistoryCueError {
    #[error(
        "a query.history cue must be a JSON array of objects with statement_id, workspace_id and start_time"
    )]
    BadCue,
}

/// The statements a cue names: statement id -> workspace id, and the
/// earliest start (epoch ms), from which the log is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryCue {
    pub statements: BTreeMap<Uuid, Uuid>,
    pub since_ms: i64,
}

fn uuid_at(row: &Value, key: &str) -> Option<Uuid> {
    Uuid::parse_str(row.get(key)?.as_str()?).ok()
}

/// The cue of an export job (its rows_json: ids, workspaces, start times).
pub fn cued_statements(rows_json: &str) -> Result<HistoryCue, HistoryCueError> {
    let rows: Vec<Value> = serde_json::from_str(rows_json).map_err(|_| HistoryCueError::BadCue)?;
    let mut statements = BTreeMap::new();
    let mut since_ms = i64::MAX;
    for row in &rows {
        let id = uuid_at(row, "statement_id").ok_or(HistoryCueError::BadCue)?;
        let ws = uuid_at(row, "workspace_id").ok_or(HistoryCueError::BadCue)?;
        let start = row
            .get("start_time")
            .and_then(Value::as_str)
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .ok_or(HistoryCueError::BadCue)?;
        since_ms = since_ms.min(start.timestamp_millis());
        statements.insert(id, ws);
    }
    if statements.is_empty() {
        return Err(HistoryCueError::BadCue);
    }
    Ok(HistoryCue {
        statements,
        since_ms,
    })
}

/// `statements-<yyyy-mm-dd>.jsonl` holds statements that finished that UTC
/// day: a statement that started at `since_ms` is in that day's file or a
/// later one.
pub fn log_file_may_hold(file_name: &str, since_ms: i64) -> bool {
    let Some(day) = file_name
        .strip_prefix("statements-")
        .and_then(|n| n.strip_suffix(".jsonl"))
    else {
        return false;
    };
    let Some(since) = DateTime::<Utc>::from_timestamp_millis(since_ms) else {
        return true;
    };
    day >= since.format("%Y-%m-%d").to_string().as_str()
}

fn ms_time(ms: Option<i64>) -> Value {
    ms.and_then(DateTime::<Utc>::from_timestamp_millis)
        .map_or(Value::Null, |t| {
            json!(t.to_rfc3339_opts(SecondsFormat::Micros, true))
        })
}

fn text(v: Option<&Value>) -> Value {
    v.and_then(Value::as_str)
        .map_or(Value::Null, |s| Value::String(s.to_string()))
}

fn number(v: Option<&Value>) -> Value {
    v.and_then(Value::as_i64).map_or(Value::Null, Value::from)
}

const FINISHED: [&str; 3] = ["succeeded", "failed", "cancelled"];

/// One statement-log line as a query.history row keyed by column name, when
/// it is a finished statement the cue names in the cued workspace; None
/// otherwise.
pub fn history_row(line: &str, cue: &HistoryCue) -> Option<(Uuid, Value)> {
    let v: Value = serde_json::from_str(line).ok()?;
    let id = uuid_at(&v, "id")?;
    let origin = v.get("origin")?;
    let ws = uuid_at(origin, "workspace_id")?;
    if cue.statements.get(&id) != Some(&ws) {
        return None;
    }
    let status = v.get("status")?.as_str()?;
    if !FINISHED.contains(&status) {
        return None;
    }
    let started = v.get("started_at")?.as_i64()?;
    let finished = v.get("finished_at").and_then(Value::as_i64);
    let tables: Vec<Value> = v
        .get("tables")
        .and_then(Value::as_array)
        .map(|t| t.iter().filter(|x| x.is_string()).cloned().collect())
        .unwrap_or_default();
    let pairs = [
        ("statement_id", json!(id.to_string())),
        ("event_time", ms_time(finished.or(Some(started)))),
        ("account_id", text(origin.get("account_id"))),
        ("workspace_id", json!(ws.to_string())),
        ("compute_id", text(origin.get("warehouse_id"))),
        ("principal", text(origin.get("principal"))),
        ("statement_kind", text(v.get("kind"))),
        ("statement_text", text(v.get("text"))),
        ("tables_read", json!(Value::Array(tables).to_string())),
        ("start_time", ms_time(Some(started))),
        (
            "duration_ms",
            finished.map_or(Value::Null, |f| json!((f - started).max(0))),
        ),
        ("rows", number(v.get("row_count"))),
        ("bytes", number(v.get("bytes_read"))),
        ("status", json!(status)),
        (
            "error_class",
            text(v.get("error").and_then(|e| e.get("error_code"))),
        ),
    ];
    let row: Map<String, Value> = pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    Some((id, Value::Object(row)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WS: &str = "6f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";
    const ID: &str = "0d6a6f5e-0f0b-4a51-8f43-2b1a1e9c7d10";

    fn cue() -> HistoryCue {
        let rows = json!([{
            "statement_id": ID, "workspace_id": WS, "start_time": "2025-12-06T05:46:40.000000Z",
        }]);
        cued_statements(&rows.to_string()).unwrap()
    }

    fn line(ws: &str, status: &str) -> String {
        json!({
            "id": ID,
            "origin": {
                "account_id": "a1b2c3d4-0000-4000-8000-000000000001",
                "workspace_id": ws, "author": WS, "principal": "carol",
                "warehouse_id": "b1b2c3d4-0000-4000-8000-000000000002", "warehouse_name": "wh",
            },
            "text": "SELECT 'it''s' FROM t", "kind": "SELECT", "tables": ["main.s.t"],
            "status": status, "error": null, "row_count": 3, "bytes_read": 512,
            "profile": null, "started_at": 1_765_000_000_000_i64,
            "finished_at": 1_765_000_000_250_i64,
        })
        .to_string()
    }

    #[test]
    fn a_finished_statement_becomes_a_row_of_every_column_with_its_text() {
        let (id, row) = history_row(&line(WS, "succeeded"), &cue()).unwrap();
        assert_eq!(id.to_string(), ID);
        let obj = row.as_object().unwrap();
        assert_eq!(obj.len(), 15);
        assert_eq!(obj["statement_text"], "SELECT 'it''s' FROM t");
        assert_eq!(obj["duration_ms"], 250);
        assert_eq!(obj["tables_read"], "[\"main.s.t\"]");
        assert_eq!(obj["start_time"], "2025-12-06T05:46:40.000000Z");
        assert_eq!(obj["event_time"], "2025-12-06T05:46:40.250000Z");
        assert_eq!(obj["error_class"], Value::Null);
    }

    #[test]
    fn other_workspaces_running_or_unknown_statements_are_skipped() {
        let c = cue();
        let other = "7f1c2a52-8f43-4c55-9d1e-3f0f1b8a0c11";
        assert!(history_row(&line(other, "succeeded"), &c).is_none());
        assert!(history_row(&line(WS, "running"), &c).is_none());
        assert!(history_row("not json", &c).is_none());
        let unknown = line(WS, "failed").replace(ID, other);
        assert!(history_row(&unknown, &c).is_none());
    }

    #[test]
    fn cues_need_ids_workspaces_and_start_times() {
        let c = cue();
        assert_eq!(c.since_ms, 1_765_000_000_000);
        assert!(cued_statements(r#"[{"statement_id": "x"}]"#).is_err());
        assert!(cued_statements("[]").is_err());
        assert!(cued_statements("{}").is_err());
    }

    #[test]
    fn only_log_files_from_the_first_start_day_are_read() {
        let since = 1_765_000_000_000; // 2025-12-06
        assert!(log_file_may_hold("statements-2025-12-06.jsonl", since));
        assert!(log_file_may_hold("statements-2026-01-01.jsonl", since));
        assert!(!log_file_may_hold("statements-2025-12-05.jsonl", since));
        assert!(!log_file_may_hold("other.jsonl", since));
    }
}
