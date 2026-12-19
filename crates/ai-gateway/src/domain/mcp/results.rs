//! Tool results (`content` text plus `structuredContent`), their size cap,
//! the guardrails on a call's arguments and result, and the summary an
//! inference table keeps of a result (counts and column names, never row
//! values: whoever may read the endpoint's payload table must not see rows
//! the caller saw).

use serde_json::{Map, Value, json};

use crate::domain::config::Guardrails;
use crate::domain::guardrails::Blocked;

/// Most bytes of one result's rows (JSON) a call returns.
pub const MAX_RESULT_BYTES: usize = 512 * 1024;

/// One tools/call result.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    pub text: String,
    pub structured: Option<Value>,
    pub is_error: bool,
}

impl ToolResult {
    /// A tool execution error the model can act on (isError).
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            text: message.into(),
            structured: None,
            is_error: true,
        }
    }

    /// A JSON answer, also given as its text (for clients that read text).
    pub fn json(value: Value) -> Self {
        Self {
            text: value.to_string(),
            structured: Some(value),
            is_error: false,
        }
    }

    pub fn to_result(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert(
            "content".into(),
            json!([{ "type": "text", "text": self.text }]),
        );
        if let Some(s) = &self.structured {
            m.insert("structuredContent".into(), s.clone());
        }
        m.insert("isError".into(), json!(self.is_error));
        m
    }

    /// What an inference table keeps of it: never a value.
    pub fn summary(&self) -> Value {
        let s = self.structured.as_ref();
        let mut v = json!({ "is_error": self.is_error, "bytes": self.text.len() });
        if let Some(cols) = s.and_then(|s| s.get("columns")) {
            v["columns"] = cols.clone();
        }
        if let Some(n) = s.and_then(|s| s.get("row_count")) {
            v["row_count"] = n.clone();
        }
        if let Some(t) = s.and_then(|s| s.get("truncated")) {
            v["truncated"] = t.clone();
        }
        v
    }
}

/// Rows as a result: at most `max_bytes` of them (whole rows), the rest
/// cut with `truncated`.
pub fn table(
    columns: Vec<String>,
    mut rows: Vec<Vec<Value>>,
    truncated: bool,
    max_bytes: usize,
) -> ToolResult {
    let mut size = 0usize;
    let mut keep = rows.len();
    for (i, row) in rows.iter().enumerate() {
        size += Value::Array(row.clone()).to_string().len() + 1;
        if size > max_bytes {
            keep = i;
            break;
        }
    }
    let cut = keep < rows.len();
    rows.truncate(keep);
    let row_count = rows.len();
    ToolResult::json(json!({
        "columns": columns,
        "rows": rows,
        "row_count": row_count,
        "truncated": truncated || cut,
    }))
}

/// Every string in `v`, checked (and masked) by the guardrails.
fn walk(g: &Guardrails, v: &mut Value) -> Result<(), Blocked> {
    match v {
        Value::String(s) => *s = g.apply(s)?,
        Value::Array(items) => items.iter_mut().try_for_each(|i| walk(g, i))?,
        Value::Object(map) => map.values_mut().try_for_each(|i| walk(g, i))?,
        _ => {}
    }
    Ok(())
}

/// The arguments of a call through the guardrails: whether any was masked.
pub fn guard_arguments(g: &Guardrails, args: &mut Map<String, Value>) -> Result<bool, Blocked> {
    let before = args.clone();
    args.values_mut().try_for_each(|v| walk(g, v))?;
    Ok(*args != before)
}

/// A result through the guardrails: whether anything was masked.
pub fn guard_result(g: &Guardrails, result: &mut ToolResult) -> Result<bool, Blocked> {
    if let Some(s) = &mut result.structured {
        let before = s.clone();
        walk(g, s)?;
        let changed = *s != before;
        if changed {
            result.text = s.to_string();
        }
        return Ok(changed);
    }
    let masked = g.apply(&result.text)?;
    let changed = masked != result.text;
    result.text = masked;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::config::PiiMode;

    #[test]
    fn a_table_is_capped_by_whole_rows_and_flagged() {
        let rows: Vec<Vec<Value>> = (0..100)
            .map(|i| vec![json!(i), json!("x".repeat(50))])
            .collect();
        let r = table(vec!["n".into(), "s".into()], rows, false, 1000);
        let s = r.structured.clone().unwrap();
        assert!(s["row_count"].as_u64().unwrap() < 100);
        assert_eq!(s["truncated"], true);
        assert!(r.text.len() < 2000);
        let small = table(vec!["n".into()], vec![vec![json!(1)]], false, 1000);
        assert_eq!(small.structured.unwrap()["truncated"], false);
    }

    #[test]
    fn a_summary_keeps_no_value() {
        let r = table(
            vec!["email".into()],
            vec![vec![json!("a@b.co")]],
            false,
            1000,
        );
        let s = r.summary().to_string();
        assert!(!s.contains("a@b.co"), "{s}");
        assert!(s.contains("email") && s.contains("row_count"));
        let content = r.to_result();
        assert_eq!(content["isError"], false);
        assert_eq!(content["content"][0]["type"], "text");
    }

    #[test]
    fn guardrails_mask_results_and_block_arguments() {
        let mask = Guardrails {
            blocked_keywords: vec!["secret plan".into()],
            pii: PiiMode::Mask,
        };
        let mut r = table(
            vec!["email".into()],
            vec![vec![json!("a@b.co")]],
            false,
            1000,
        );
        assert_eq!(guard_result(&mask, &mut r), Ok(true));
        assert!(!r.text.contains("a@b.co") && r.text.contains("REDACTED_EMAIL"));
        let mut args = Map::new();
        args.insert("question".into(), json!("what is the SECRET PLAN"));
        assert_eq!(guard_arguments(&mask, &mut args), Err(Blocked::Keyword));
        let mut fine = Map::new();
        fine.insert("n".into(), json!(3));
        assert_eq!(guard_arguments(&mask, &mut fine), Ok(false));
    }
}
