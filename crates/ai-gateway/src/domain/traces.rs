//! Reading an endpoint's traces table (phase 13): the statements the
//! gateway's DuckDB engine runs as the caller, and their rows as trace
//! summaries and spans. Every value spliced into SQL is a number or a
//! checked hex id. Pure.

use serde::Serialize;
use serde_json::{Map, Value};

use super::AiError;
use super::otlp::trace_id;
use super::vector::ident;
use lake_query_gateway::domain::statement::alias;

/// Most traces one list returns.
pub const MAX_TRACES: u32 = 200;
/// Default list size.
pub const DEFAULT_TRACES: u32 = 50;
/// Most spans one trace returns.
pub const MAX_SPANS_READ: u32 = 5_000;
/// Default window: the last 24 hours.
pub const DEFAULT_WINDOW_MS: i64 = 24 * 3_600_000;

/// The traces table as the engine names it (`"lake_<c>"."<s>"."<t>"`) and
/// its catalog.
pub fn table_ref(full_name: &str) -> Result<(String, String), AiError> {
    let mut parts = full_name.splitn(3, '.');
    let (Some(c), Some(s), Some(t)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(AiError::Unavailable(
            "the traces table name is malformed".into(),
        ));
    };
    Ok((
        format!("{}.{}.{}", ident(&alias(c)), ident(s), ident(t)),
        c.to_string(),
    ))
}

/// One page of trace summaries in [start_us, end_us), newest first.
pub fn list_sql(
    table: &str,
    (start_us, end_us): (i64, i64),
    limit: u32,
    errors_only: bool,
) -> String {
    let having = if errors_only {
        " HAVING count(*) FILTER (WHERE status = 'ERROR') > 0"
    } else {
        ""
    };
    format!(
        "SELECT trace_id, min(start_time_us) AS start_us, max(end_time_us) AS end_us, \
         count(*) AS spans, count(*) FILTER (WHERE status = 'ERROR') AS errors, \
         min(name) FILTER (WHERE parent_span_id IS NULL) AS root_span, \
         min(principal) AS principal, string_agg(DISTINCT source, ',') AS sources \
         FROM {table} WHERE start_time_us >= {start_us} AND start_time_us < {end_us} \
         GROUP BY trace_id{having} ORDER BY start_us DESC LIMIT {limit}"
    )
}

/// Every span of one trace, by start.
pub fn spans_sql(table: &str, trace: &str) -> Result<String, AiError> {
    let id = trace_id(trace).ok_or_else(|| {
        AiError::Invalid("INVALID_PARAMETER_VALUE: trace_id is 32 hex characters".into())
    })?;
    Ok(format!(
        "SELECT trace_id, span_id, parent_span_id, name, kind, start_time_us, end_time_us, \
         status, status_message, attributes, events, service_name, source \
         FROM {table} WHERE trace_id = '{id}' ORDER BY start_time_us, span_id \
         LIMIT {MAX_SPANS_READ}"
    ))
}

/// openapi TraceSummary.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TraceSummary {
    pub trace_id: String,
    pub root_span: Option<String>,
    pub start_time_us: i64,
    pub duration_ms: f64,
    pub span_count: i64,
    pub error_count: i64,
    pub principal: Option<String>,
    pub sources: Vec<String>,
}

/// openapi TraceSpan.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TraceSpan {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub name: String,
    pub kind: String,
    pub start_time_us: i64,
    pub end_time_us: i64,
    pub status: String,
    pub status_message: Option<String>,
    pub attributes: Map<String, Value>,
    pub events: Vec<Value>,
    pub service_name: Option<String>,
    pub source: String,
}

fn int(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(String::from)
}

/// A summary from a `list_sql` row (columns in its order).
pub fn summary(row: &[Value]) -> Option<TraceSummary> {
    let start = int(row.get(1));
    let end = int(row.get(2)).max(start);
    Some(TraceSummary {
        trace_id: text(row.first())?,
        start_time_us: start,
        duration_ms: (end - start) as f64 / 1_000.0,
        span_count: int(row.get(3)),
        error_count: int(row.get(4)),
        root_span: text(row.get(5)),
        principal: text(row.get(6)),
        sources: text(row.get(7))
            .map(|s| s.split(',').map(String::from).collect())
            .unwrap_or_default(),
    })
}

/// A span from a `spans_sql` row (columns in its order).
pub fn span(row: &[Value]) -> Option<TraceSpan> {
    let json = |i: usize| text(row.get(i)).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    Some(TraceSpan {
        trace_id: text(row.first())?,
        span_id: text(row.get(1))?,
        parent_span_id: text(row.get(2)),
        name: text(row.get(3)).unwrap_or_default(),
        kind: text(row.get(4)).unwrap_or_else(|| "UNSPECIFIED".into()),
        start_time_us: int(row.get(5)),
        end_time_us: int(row.get(6)),
        status: text(row.get(7)).unwrap_or_else(|| "UNSET".into()),
        status_message: text(row.get(8)),
        attributes: json(9)
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default(),
        events: json(10)
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default(),
        service_name: text(row.get(11)),
        source: text(row.get(12)).unwrap_or_else(|| "client".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn statements_quote_names_and_check_ids() {
        let (table, catalog) = table_ref("main.ai.chat_traces").unwrap();
        assert_eq!(catalog, "main");
        assert!(table.ends_with("\"ai\".\"chat_traces\""), "{table}");
        let sql = list_sql(&table, (1, 2), 10, true);
        assert!(sql.contains("HAVING") && sql.contains("LIMIT 10"), "{sql}");
        assert!(spans_sql(&table, "x' OR 1=1 --").is_err());
        let sql = spans_sql(&table, "4BF92F3577B34DA6A3CE929D0E0E4736").unwrap();
        assert!(sql.contains("'4bf92f3577b34da6a3ce929d0e0e4736'"), "{sql}");
        assert!(table_ref("nodots").is_err());
    }

    #[test]
    fn rows_become_summaries_and_spans() {
        let s = summary(&[
            json!("t1"),
            json!(1_000),
            json!("3500"),
            json!(3),
            json!(1),
            json!("chat chat"),
            json!("ann"),
            json!("client,gateway"),
        ])
        .unwrap();
        assert_eq!((s.duration_ms, s.span_count, s.error_count), (2.5, 3, 1));
        assert_eq!(s.sources, ["client", "gateway"]);
        let sp = span(&[
            json!("t1"),
            json!("s1"),
            Value::Null,
            json!("chat chat"),
            json!("SERVER"),
            json!(1),
            json!(2),
            json!("OK"),
            Value::Null,
            json!("{\"gen_ai.request.model\":\"chat\"}"),
            json!("[]"),
            json!("lake-ai-gateway"),
            json!("gateway"),
        ])
        .unwrap();
        assert_eq!(sp.attributes["gen_ai.request.model"], "chat");
        assert_eq!(sp.parent_span_id, None);
        assert!(span(&[Value::Null]).is_none());
    }
}
