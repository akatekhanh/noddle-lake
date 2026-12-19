//! Evaluation jobs (phase 17, business-spec ai.evaluation): the glue that
//! reads a dataset through the catalog as the run-as principal, asks the
//! AI gateway to score each example (scoreEvaluationExample - the gateway
//! calls the candidate and the judges; this worker never builds a prompt)
//! and writes `<dataset>_eval_<run>`. Its last stdout line carries
//! per-scorer counts only (M1), which the agent puts in the job's summary.
//!
//! The spec is the job's JobSpec.sql (one JSON document, passed as the one
//! statement on stdin) with LAKE_EVALUATION set; pure parts here, the
//! gateway client in `client`, the run in `run`.

pub mod client;
pub mod run;

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::sql::{ident, literal};

/// Most examples one run scores, whatever the spec says.
pub const MAX_ROWS: u64 = 5000;
/// Rows per INSERT.
pub const BATCH: usize = 100;
/// The evaluation columns a dataset may have.
const COLUMNS: [&str; 5] = [
    "request",
    "expected_response",
    "expected_facts",
    "guidelines",
    "source_trace_id",
];

/// The job's spec (metastore `application::ai::evaluation::job`).
#[derive(Clone, Debug, Deserialize)]
pub struct EvalSpec {
    pub run_id: String,
    /// `catalog.schema.table`.
    pub dataset_table: String,
    pub results_table: String,
    #[serde(default)]
    pub columns: Vec<String>,
    pub candidate_endpoint: String,
    #[serde(default)]
    pub judge_endpoint: Option<String>,
    /// openapi EvaluationScorer documents, names filled in.
    pub scorers: Vec<Value>,
    pub max_rows: u64,
}

impl EvalSpec {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s: EvalSpec =
            serde_json::from_str(raw).map_err(|e| format!("invalid evaluation spec: {e}"))?;
        if s.scorers.is_empty() || !s.columns.iter().any(|c| c == "request") {
            return Err("invalid evaluation spec: no scorers or no request column".into());
        }
        Ok(s)
    }

    /// The scorer names that may name result columns.
    pub fn scorer_names(&self) -> Vec<String> {
        self.scorers
            .iter()
            .filter_map(|s| s["name"].as_str())
            .filter(|n| column_name_ok(n))
            .map(String::from)
            .collect()
    }
}

fn column_name_ok(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// `alias.schema.table` of a three-level name inside the attached catalog.
pub fn table_in(alias: &str, full: &str) -> Result<String, String> {
    let mut p = full.splitn(3, '.');
    match (p.next(), p.next(), p.next()) {
        (Some(_), Some(s), Some(t)) => Ok(format!("{}.{}.{}", ident(alias), ident(s), ident(t))),
        _ => Err(format!("{full} is not catalog.schema.table")),
    }
}

/// The dataset read: its evaluation columns, at most `max_rows` rows.
pub fn select_sql(alias: &str, spec: &EvalSpec) -> Result<String, String> {
    let cols: Vec<String> = COLUMNS
        .iter()
        .filter(|c| spec.columns.iter().any(|x| x == *c))
        .map(|c| format!("CAST({} AS VARCHAR) AS {}", ident(c), ident(c)))
        .collect();
    Ok(format!(
        "SELECT {} FROM {} WHERE {} IS NOT NULL LIMIT {}",
        cols.join(", "),
        table_in(alias, &spec.dataset_table)?,
        ident("request"),
        spec.max_rows.clamp(1, MAX_ROWS)
    ))
}

/// A list column's value: a JSON array of strings, else one item per line.
fn list(v: Option<&Value>) -> Vec<String> {
    let Some(text) = v
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
    else {
        return vec![];
    };
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text) {
        return items
            .iter()
            .filter_map(|i| i.as_str().map(String::from))
            .collect();
    }
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// An example (openapi EvaluationExample) from a dataset row.
pub fn example(row: &Map<String, Value>) -> Option<Value> {
    let text = |k: &str| row.get(k).and_then(Value::as_str).map(String::from);
    Some(json!({
        "request": text("request").filter(|r| !r.trim().is_empty())?,
        "expected_response": text("expected_response"),
        "expected_facts": list(row.get("expected_facts")),
        "guidelines": list(row.get("guidelines")),
        "source_trace_id": text("source_trace_id"),
    }))
}

/// The result table's DDL: fixed columns, then `<scorer>_passed` and
/// `<scorer>_rationale` per scorer.
pub fn create_sql(alias: &str, spec: &EvalSpec) -> Result<String, String> {
    let mut cols = vec![
        "row_number BIGINT",
        "run_id VARCHAR",
        "request VARCHAR",
        "expected_response VARCHAR",
        "response VARCHAR",
        "error VARCHAR",
        "latency_ms BIGINT",
        "input_tokens BIGINT",
        "output_tokens BIGINT",
        "trace_id VARCHAR",
        "passed BOOLEAN",
        "scores VARCHAR",
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    for n in spec.scorer_names() {
        cols.push(format!("{} BOOLEAN", ident(&format!("{n}_passed"))));
        cols.push(format!("{} VARCHAR", ident(&format!("{n}_rationale"))));
    }
    Ok(format!(
        "CREATE TABLE IF NOT EXISTS {} ({})",
        table_in(alias, &spec.results_table)?,
        cols.join(", ")
    ))
}

/// One scored example.
#[derive(Clone, Debug, PartialEq)]
pub struct Scored {
    pub row_number: u64,
    pub example: Value,
    /// The gateway's EvaluationResult, or why scoring failed.
    pub result: Result<Value, String>,
}

fn text_sql(v: Option<&str>) -> String {
    v.map_or_else(|| "NULL".into(), literal)
}

fn bool_sql(v: Option<bool>) -> String {
    v.map_or_else(|| "NULL".into(), |b| b.to_string())
}

/// Whether every scorer that decided passed (None when none decided).
fn all_passed(scores: &[Value]) -> Option<bool> {
    let decided: Vec<bool> = scores
        .iter()
        .filter_map(|s| s["passed"].as_bool())
        .collect();
    (!decided.is_empty()).then(|| decided.iter().all(|p| *p))
}

/// One VALUES tuple, in `create_sql` column order.
pub fn values_sql(s: &Scored, spec: &EvalSpec) -> String {
    let e = &s.example;
    let empty = json!({});
    let (r, error) = match &s.result {
        Ok(r) => (r, r["error"].as_str().map(String::from)),
        Err(why) => (&empty, Some(why.clone())),
    };
    let scores: Vec<Value> = r["scores"].as_array().cloned().unwrap_or_default();
    let int = |k: &str| {
        r[k].as_i64()
            .map_or_else(|| "NULL".into(), |n| n.to_string())
    };
    let mut cells = vec![
        s.row_number.to_string(),
        literal(&spec.run_id),
        text_sql(e["request"].as_str()),
        text_sql(e["expected_response"].as_str()),
        text_sql(r["response"].as_str()),
        text_sql(error.as_deref()),
        int("latency_ms"),
        int("input_tokens"),
        int("output_tokens"),
        text_sql(r["trace_id"].as_str()),
        bool_sql(s.result.as_ref().ok().and_then(|_| all_passed(&scores))),
        literal(&Value::Array(scores.clone()).to_string()),
    ];
    for n in spec.scorer_names() {
        let v = scores.iter().find(|x| x["scorer"] == n.as_str());
        cells.push(bool_sql(v.and_then(|x| x["passed"].as_bool())));
        cells.push(text_sql(v.and_then(|x| x["rationale"].as_str())));
    }
    format!("({})", cells.join(", "))
}

/// The INSERT of one batch.
pub fn insert_sql(alias: &str, spec: &EvalSpec, batch: &[Scored]) -> Result<String, String> {
    let values: Vec<String> = batch.iter().map(|s| values_sql(s, spec)).collect();
    Ok(format!(
        "INSERT INTO {} VALUES {}",
        table_in(alias, &spec.results_table)?,
        values.join(", ")
    ))
}

/// The run's counts (the job's summary, M1): rows, failed rows and, per
/// scorer, passed / failed / skipped.
pub fn summary(spec: &EvalSpec, scored: &[Scored]) -> Value {
    let mut per: BTreeMap<String, [u64; 3]> = spec
        .scorer_names()
        .into_iter()
        .map(|n| (n, [0, 0, 0]))
        .collect();
    let mut failed_rows = 0u64;
    for s in scored {
        let Ok(r) = &s.result else {
            failed_rows += 1;
            continue;
        };
        if r["error"].is_string() {
            failed_rows += 1;
        }
        for v in r["scores"].as_array().into_iter().flatten() {
            let Some(c) = v["scorer"].as_str().and_then(|n| per.get_mut(n)) else {
                continue;
            };
            match v["passed"].as_bool() {
                Some(true) => c[0] += 1,
                Some(false) => c[1] += 1,
                None => c[2] += 1,
            }
        }
    }
    let scorers: Map<String, Value> = per
        .into_iter()
        .map(|(n, [p, f, s])| (n, json!({"passed": p, "failed": f, "skipped": s})))
        .collect();
    json!({
        "event": "evaluation",
        "rows": scored.len(),
        "failed_rows": failed_rows,
        "scorers": scorers,
    })
}

#[cfg(test)]
mod tests;
