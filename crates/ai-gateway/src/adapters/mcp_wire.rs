//! The MCP backend's reading of other services' answers (phase 16): the
//! query gateway's Statement JSON and askQaSpace's event stream. Pure.

use serde_json::Value;
use uuid::Uuid;

use crate::ports::mcp::{SpaceAnswer, StatementOutcome};

/// Statement JSON as an outcome, or None while it runs.
pub fn outcome(statement: &Value) -> Option<StatementOutcome> {
    let status = statement.get("status").and_then(Value::as_str)?;
    match status {
        "succeeded" => {
            let columns = statement
                .get("columns")
                .and_then(Value::as_array)
                .map(|cs| {
                    cs.iter()
                        .filter_map(|c| c.get("name").and_then(Value::as_str).map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let rows = statement
                .get("rows")
                .and_then(Value::as_array)
                .map(|rs| {
                    rs.iter()
                        .map(|r| r.as_array().cloned().unwrap_or_default())
                        .collect()
                })
                .unwrap_or_default();
            let truncated = statement.get("truncated").and_then(Value::as_bool) == Some(true);
            Some(StatementOutcome::Succeeded {
                columns,
                rows,
                truncated,
            })
        }
        "failed" | "cancelled" => {
            let error = statement.get("error");
            let field = |k: &str| {
                error
                    .and_then(|e| e.get(k))
                    .and_then(Value::as_str)
                    .map(String::from)
            };
            Some(StatementOutcome::Failed {
                error_code: field("error_code").unwrap_or_else(|| status.to_ascii_uppercase()),
                message: field("message").unwrap_or_else(|| format!("the statement {status}")),
            })
        }
        _ => None,
    }
}

/// askQaSpace's event stream (`event:` / `data:` frames) read whole.
pub fn space_answer(conversation_id: Uuid, text: &str) -> SpaceAnswer {
    let mut a = SpaceAnswer {
        conversation_id,
        ..Default::default()
    };
    for frame in text.split("\n\n") {
        let mut event = "message";
        let mut data = String::new();
        for line in frame.lines() {
            if let Some(e) = line.strip_prefix("event:") {
                event = e.trim();
            } else if let Some(d) = line.strip_prefix("data:") {
                data.push_str(d.trim());
            }
        }
        let Ok(v) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        match event {
            "sql" => {
                a.sql = s("sql");
                a.trusted = v.get("trusted").and_then(Value::as_bool) == Some(true);
                a.trusted_question = s("trusted_question");
                a.tables_used = v
                    .get("tables_used")
                    .and_then(Value::as_array)
                    .map(|t| {
                        t.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "result" => a.warehouse_id = s("warehouse_id").and_then(|w| w.parse().ok()),
            "done" => {
                a.message_id = s("message_id").and_then(|m| m.parse().ok());
                a.status = s("status");
                a.explanation = s("explanation");
            }
            "error" => {
                a.error = Some((
                    s("error_code").unwrap_or_else(|| "FAILED".into()),
                    s("message").unwrap_or_default(),
                ));
            }
            _ => {}
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn statements_finish_succeeded_or_failed() {
        let ok = json!({"statement_id": "s", "status": "succeeded", "columns": [{"name": "n", "type": "BIGINT"}], "rows": [[1]], "truncated": true});
        assert_eq!(
            outcome(&ok),
            Some(StatementOutcome::Succeeded {
                columns: vec!["n".into()],
                rows: vec![vec![json!(1)]],
                truncated: true
            })
        );
        let denied = json!({"status": "failed", "error": {"error_code": "PERMISSION_DENIED", "message": "no SELECT"}});
        assert_eq!(
            outcome(&denied),
            Some(StatementOutcome::Failed {
                error_code: "PERMISSION_DENIED".into(),
                message: "no SELECT".into()
            })
        );
        assert_eq!(outcome(&json!({"status": "running"})), None);
    }

    #[test]
    fn an_answer_is_read_from_its_events() {
        let id = Uuid::from_u128(9);
        let text = "event: status\ndata: {\"state\":\"matching\"}\n\n\
            event: sql\ndata: {\"sql\":\"select 1\",\"trusted\":true,\"trusted_question\":\"q\",\"parameters\":[],\"tables_used\":[\"a.b.c\"]}\n\n\
            event: result\ndata: {\"fetch\":\"browser\",\"warehouse_id\":\"00000000-0000-0000-0000-000000000001\",\"max_rows\":100}\n\n\
            event: done\ndata: {\"message_id\":\"00000000-0000-0000-0000-000000000002\",\"status\":\"answered\",\"explanation\":\"e\"}\n\n";
        let a = space_answer(id, text);
        assert_eq!(a.sql.as_deref(), Some("select 1"));
        assert!(a.trusted);
        assert_eq!(a.tables_used, vec!["a.b.c".to_string()]);
        assert_eq!(a.warehouse_id, Some(Uuid::from_u128(1)));
        assert_eq!(a.message_id, Some(Uuid::from_u128(2)));
        assert_eq!(a.status.as_deref(), Some("answered"));
        let failed = space_answer(
            id,
            "event: error\ndata: {\"error_code\":\"PERMISSION_DENIED\",\"message\":\"m\"}\n\n",
        );
        assert_eq!(failed.error, Some(("PERMISSION_DENIED".into(), "m".into())));
    }
}
