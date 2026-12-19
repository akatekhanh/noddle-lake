//! Evaluation datasets and runs, and review labels (phase 17,
//! business-spec ai.evaluation and ai.review_app): the definitions the
//! control plane keeps (M1) - which table is a dataset, a run's endpoints,
//! scorers and result table, and the per-scorer counts its job reports -
//! and the columns of the lake tables the data plane writes. Rows, answers,
//! judge prompts, rationales and labels are M2 and never come here. Pure.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

/// Most scorers of one run.
pub const MAX_SCORERS: usize = 20;
/// Default and most rows one run scores.
pub const DEFAULT_ROWS: i32 = 500;
pub const MAX_ROWS: i32 = 5000;
const MAX_LABEL: usize = 100;
const MAX_VALUE: usize = 1000;
const MAX_GUIDELINES: usize = 20;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(format!("INVALID_PARAMETER_VALUE: {}", msg.into()))
}

/// What a scorer checks (openapi EvaluationScorer.type).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScorerType {
    Correctness,
    Groundedness,
    Relevance,
    Safety,
    Guidelines,
    Contains,
    Regex,
    JsonValid,
    Latency,
    TokenBudget,
}

impl ScorerType {
    pub fn as_str(self) -> &'static str {
        match self {
            ScorerType::Correctness => "correctness",
            ScorerType::Groundedness => "groundedness",
            ScorerType::Relevance => "relevance",
            ScorerType::Safety => "safety",
            ScorerType::Guidelines => "guidelines",
            ScorerType::Contains => "contains",
            ScorerType::Regex => "regex",
            ScorerType::JsonValid => "json_valid",
            ScorerType::Latency => "latency",
            ScorerType::TokenBudget => "token_budget",
        }
    }

    /// An LLM judge (needs a judge endpoint).
    pub fn is_judge(self) -> bool {
        matches!(
            self,
            ScorerType::Correctness
                | ScorerType::Groundedness
                | ScorerType::Relevance
                | ScorerType::Safety
                | ScorerType::Guidelines
        )
    }
}

/// One scorer (openapi EvaluationScorer).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scorer {
    #[serde(rename = "type")]
    pub kind: ScorerType,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guidelines: Vec<String>,
}

/// A scorer name: it names result columns (`<name>_passed`).
fn scorer_name_ok(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// Check a run's scorers: names filled from the type and unique, values
/// and limits where the type needs them.
pub fn check_scorers(scorers: Vec<Scorer>) -> Result<Vec<Scorer>, DomainError> {
    if scorers.is_empty() || scorers.len() > MAX_SCORERS {
        return Err(invalid(format!("a run has 1 to {MAX_SCORERS} scorers")));
    }
    let mut out: Vec<Scorer> = Vec::new();
    for mut s in scorers {
        if s.name.trim().is_empty() {
            s.name = s.kind.as_str().to_string();
        }
        s.name = s.name.trim().to_string();
        if !scorer_name_ok(&s.name) {
            return Err(invalid(format!(
                "scorer name {:?} must be lowercase letters, digits and '_' (at most 40, a letter first)",
                s.name
            )));
        }
        if out.iter().any(|o| o.name == s.name) {
            return Err(invalid(format!("scorer name {} is used twice", s.name)));
        }
        let value = s.value.as_deref().map(str::trim).unwrap_or_default();
        match s.kind {
            ScorerType::Contains | ScorerType::Regex if value.is_empty() => {
                return Err(invalid(format!("scorer {} needs a value", s.name)));
            }
            ScorerType::Latency | ScorerType::TokenBudget if s.limit.is_none_or(|l| l < 1) => {
                return Err(invalid(format!("scorer {} needs a positive limit", s.name)));
            }
            _ => {}
        }
        if value.len() > MAX_VALUE {
            return Err(invalid(format!(
                "a scorer value is at most {MAX_VALUE} characters"
            )));
        }
        if s.guidelines.len() > MAX_GUIDELINES || s.guidelines.iter().any(|g| g.len() > MAX_VALUE) {
            return Err(invalid(format!(
                "a scorer has at most {MAX_GUIDELINES} guidelines of at most {MAX_VALUE} characters"
            )));
        }
        out.push(s);
    }
    Ok(out)
}

/// A registered evaluation dataset (evaluation_datasets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvaluationDataset {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub table_id: Uuid,
    /// The evaluation columns the table had when registered.
    pub columns: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
}

/// An evaluation run's definition (evaluation_runs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvaluationRun {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub dataset_id: Uuid,
    pub dataset_table_id: Uuid,
    pub candidate_endpoint: String,
    /// `catalog.schema.model/version` the candidate served at creation.
    pub candidate_entity: Option<String>,
    pub judge_endpoint: Option<String>,
    pub scorers: Vec<Scorer>,
    pub label: Option<String>,
    pub max_rows: i32,
    pub results_table: String,
    pub job_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
}

/// Check a run's label and row cap.
pub fn check_run(label: Option<&str>, max_rows: Option<i32>) -> Result<i32, DomainError> {
    if label.is_some_and(|l| l.len() > MAX_LABEL) {
        return Err(invalid(format!("label is at most {MAX_LABEL} characters")));
    }
    let rows = max_rows.unwrap_or(DEFAULT_ROWS);
    if !(1..=MAX_ROWS).contains(&rows) {
        return Err(invalid(format!("max_rows is 1 to {MAX_ROWS}")));
    }
    Ok(rows)
}

/// The run's result table: `<dataset table>_eval_<8 hex of the run id>`
/// in the dataset's schema.
pub fn results_table(dataset: &str, run: Uuid) -> String {
    let short = &run.simple().to_string()[..8];
    let (prefix, name) = dataset.rsplit_once('.').unwrap_or(("", dataset));
    let name: String = name.chars().take(200).collect();
    if prefix.is_empty() {
        format!("{name}_eval_{short}")
    } else {
        format!("{prefix}.{name}_eval_{short}")
    }
}

/// One scorer's counts from a run's job result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScorerCounts {
    pub scorer: String,
    pub passed: i64,
    pub failed: i64,
    pub skipped: i64,
}

/// What an evaluation job reported (its CompleteJob summary, counts only):
/// rows, failed rows and per-scorer counts, in the run's scorer order.
pub fn counts(
    result: Option<&Value>,
    scorers: &[Scorer],
) -> (Option<i64>, Option<i64>, Vec<ScorerCounts>) {
    let Some(r) = result else {
        return (None, None, vec![]);
    };
    let int = |v: &Value, k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
    let per = r.get("scorers");
    let rows = scorers
        .iter()
        .filter_map(|s| {
            let c = per?.get(&s.name)?;
            Some(ScorerCounts {
                scorer: s.name.clone(),
                passed: int(c, "passed"),
                failed: int(c, "failed"),
                skipped: int(c, "skipped"),
            })
        })
        .collect();
    (
        r.get("rows").and_then(Value::as_i64),
        r.get("failed_rows").and_then(Value::as_i64),
        rows,
    )
}

/// The evaluation columns a dataset table may have, in write order.
pub const EVALUATION_COLUMNS: [&str; 5] = [
    "request",
    "expected_response",
    "expected_facts",
    "guidelines",
    "source_trace_id",
];

/// Columns of a dataset table created empty: (name, Iceberg type, required).
pub const DATASET_COLUMNS: &[(&str, &str, bool)] = &[
    ("request", "string", true),
    ("expected_response", "string", false),
    ("expected_facts", "string", false),
    ("guidelines", "string", false),
    ("source_trace_id", "string", false),
    ("created_at", "timestamptz", false),
];

/// Columns of an endpoint's assessments table (one row per label).
pub const ASSESSMENT_COLUMNS: &[(&str, &str, bool)] = &[
    ("assessment_id", "string", true),
    ("trace_id", "string", true),
    ("endpoint", "string", true),
    ("rating", "string", true),
    ("rationale", "string", false),
    ("expected_response", "string", false),
    ("request", "string", false),
    ("response", "string", false),
    ("labeler", "string", true),
    ("event_time", "timestamptz", true),
];

/// The table property that marks an endpoint's assessments table.
pub const ASSESSMENTS_OF: &str = "noddle.assessments_of";

/// The Iceberg schema (JSON) of `columns`.
pub fn iceberg_schema(columns: &[(&str, &str, bool)]) -> Value {
    let fields: Vec<Value> = columns
        .iter()
        .zip(1i64..)
        .map(|((name, kind, required), id)| {
            json!({"id": id, "name": name, "required": required, "type": kind})
        })
        .collect();
    json!({"type": "struct", "schema-id": 0, "fields": fields})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scorers(v: Value) -> Result<Vec<Scorer>, DomainError> {
        check_scorers(serde_json::from_value(v).map_err(|e| invalid(e.to_string()))?)
    }

    #[test]
    fn scorers_are_named_and_checked() {
        let ok = scorers(json!([
            {"type": "correctness"},
            {"type": "contains", "name": "mentions_total", "value": "total"},
            {"type": "latency", "limit": 2000},
            {"type": "guidelines", "guidelines": ["Answer in English."]}
        ]))
        .unwrap();
        assert_eq!(ok[0].name, "correctness");
        assert!(ok[0].kind.is_judge() && !ok[1].kind.is_judge());
        for bad in [
            json!([]),
            json!([{"type": "contains"}]),
            json!([{"type": "regex", "value": "  "}]),
            json!([{"type": "latency"}]),
            json!([{"type": "token_budget", "limit": 0}]),
            json!([{"type": "safety"}, {"type": "safety"}]),
            json!([{"type": "safety", "name": "Bad Name"}]),
            json!([{"type": "unknown"}]),
        ] {
            assert!(scorers(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_results_table_sits_next_to_the_dataset() {
        let run = Uuid::parse_str("0b7f3c2e-8a51-4d2f-9a35-1f2e3d4c5b6a").unwrap();
        assert_eq!(
            results_table("main.eval.qa", run),
            "main.eval.qa_eval_0b7f3c2e"
        );
        assert!(check_run(Some("v2"), None).is_ok_and(|r| r == DEFAULT_ROWS));
        assert!(check_run(None, Some(0)).is_err());
        assert!(check_run(None, Some(MAX_ROWS + 1)).is_err());
    }

    #[test]
    fn counts_come_from_the_job_summary_in_scorer_order() {
        let s = scorers(json!([{"type": "safety"}, {"type": "json_valid"}])).unwrap();
        let result = json!({"kind": "evaluation", "rows": 3, "failed_rows": 1,
            "scorers": {"json_valid": {"passed": 1, "failed": 2, "skipped": 0},
                        "safety": {"passed": 3, "failed": 0, "skipped": 0}}});
        let (rows, failed, per) = counts(Some(&result), &s);
        assert_eq!((rows, failed), (Some(3), Some(1)));
        assert_eq!(per[0].scorer, "safety");
        assert_eq!((per[1].passed, per[1].failed), (1, 2));
        assert_eq!(counts(None, &s), (None, None, vec![]));
    }

    #[test]
    fn schemas_list_the_columns_in_order() {
        let v = iceberg_schema(ASSESSMENT_COLUMNS);
        assert_eq!(v["fields"][0]["name"], "assessment_id");
        assert_eq!(
            v["fields"].as_array().unwrap().len(),
            ASSESSMENT_COLUMNS.len()
        );
        assert_eq!(
            iceberg_schema(DATASET_COLUMNS)["fields"][0]["required"],
            true
        );
    }
}

/// (name, type) of the current schema's columns of Iceberg table metadata.
pub fn table_columns(metadata: Option<&Value>) -> Vec<(String, String)> {
    let Some(m) = metadata else { return vec![] };
    let current = m
        .get("current-schema-id")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let schemas = m.get("schemas").and_then(Value::as_array);
    let schema = schemas.and_then(|s| {
        s.iter()
            .find(|x| x.get("schema-id").and_then(Value::as_i64) == Some(current))
            .or_else(|| s.first())
    });
    schema
        .and_then(|s| s.get("fields"))
        .and_then(Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|f| {
                    let name = f.get("name")?.as_str()?.to_string();
                    let kind = f
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    Some((name, kind))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The evaluation columns a table has (string columns of those names), in
/// EVALUATION_COLUMNS order; INVALID_PARAMETER_VALUE without a string
/// request column.
pub fn dataset_columns(metadata: Option<&Value>) -> Result<Vec<String>, DomainError> {
    let cols = table_columns(metadata);
    let found: Vec<String> = EVALUATION_COLUMNS
        .iter()
        .filter(|c| {
            cols.iter()
                .any(|(n, t)| n.eq_ignore_ascii_case(c) && t == "string")
        })
        .map(|c| c.to_string())
        .collect();
    if !found.iter().any(|c| c == "request") {
        return Err(invalid(
            "an evaluation dataset needs a string column named request",
        ));
    }
    Ok(found)
}

#[cfg(test)]
mod column_tests {
    use super::*;

    #[test]
    fn dataset_columns_need_a_string_request() {
        let meta = json!({"current-schema-id": 1, "schemas": [
            {"schema-id": 0, "fields": [{"name": "old", "type": "string"}]},
            {"schema-id": 1, "fields": [
                {"name": "request", "type": "string"},
                {"name": "guidelines", "type": "string"},
                {"name": "expected_response", "type": "int"},
                {"name": "other", "type": "string"}]}]});
        assert_eq!(
            dataset_columns(Some(&meta)).unwrap(),
            vec!["request".to_string(), "guidelines".to_string()]
        );
        let none = json!({"current-schema-id": 0, "schemas": [
            {"schema-id": 0, "fields": [{"name": "request", "type": "long"}]}]});
        assert!(dataset_columns(Some(&none)).is_err());
        assert!(dataset_columns(None).is_err());
    }
}
