//! Review labels and dataset examples as lake rows (phase 17,
//! business-spec ai.review_app and ai.evaluation): an assessment row of an
//! endpoint's `<prefix>_assessments` table, an example row of a dataset's
//! table (only the evaluation columns it has), and the statement that
//! reads labels back. Every value spliced into SQL is a number or a checked
//! hex id. Pure.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::AiError;
use super::eval::{Example, MAX_TEXT};
use super::otlp::trace_id;
use super::rows::{Cell, Row, cap};

/// Most bytes of a rationale.
pub const MAX_RATIONALE: usize = 8000;
/// Most labels one list returns, and the default.
pub const MAX_ASSESSMENTS: u32 = 500;
pub const DEFAULT_ASSESSMENTS: u32 = 100;
/// Most examples one append takes.
pub const MAX_APPEND: usize = 500;

/// Thumbs up or down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Up,
    Down,
}

impl Rating {
    pub fn as_str(self) -> &'static str {
        match self {
            Rating::Up => "up",
            Rating::Down => "down",
        }
    }
}

/// createTraceAssessment's body.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AssessmentRequest {
    pub trace_id: String,
    pub rating: Rating,
    #[serde(default)]
    pub rationale: Option<String>,
    #[serde(default)]
    pub expected_response: Option<String>,
    #[serde(default)]
    pub request: Option<String>,
    #[serde(default)]
    pub response: Option<String>,
    #[serde(default)]
    pub dataset: Option<String>,
}

fn invalid(m: impl Into<String>) -> AiError {
    AiError::Invalid(format!("INVALID_PARAMETER_VALUE: {}", m.into()))
}

fn text(s: &Option<String>) -> Cell {
    Cell::Text(
        s.as_ref()
            .map(|t| cap(t.clone(), MAX_TEXT).0)
            .filter(|t| !t.is_empty()),
    )
}

impl AssessmentRequest {
    /// Checked: a 32-hex trace id (lowercased), bounded texts.
    pub fn checked(mut self) -> Result<Self, AiError> {
        self.trace_id =
            trace_id(&self.trace_id).ok_or_else(|| invalid("trace_id is 32 hex characters"))?;
        if self
            .rationale
            .as_ref()
            .is_some_and(|r| r.len() > MAX_RATIONALE)
        {
            return Err(invalid(format!(
                "rationale is at most {MAX_RATIONALE} bytes"
            )));
        }
        let long = |s: &Option<String>| s.as_ref().is_some_and(|t| t.len() > MAX_TEXT);
        if long(&self.expected_response) || long(&self.request) || long(&self.response) {
            return Err(invalid(format!(
                "request, response and expected_response are at most {MAX_TEXT} bytes"
            )));
        }
        Ok(self)
    }

    /// The assessments table row.
    pub fn row(&self, id: &str, endpoint: &str, labeler: &str, at_ms: i64) -> Row {
        vec![
            ("assessment_id", Cell::Text(Some(id.to_string()))),
            ("trace_id", Cell::Text(Some(self.trace_id.clone()))),
            ("endpoint", Cell::Text(Some(endpoint.to_string()))),
            ("rating", Cell::Text(Some(self.rating.as_str().to_string()))),
            ("rationale", text(&self.rationale)),
            ("expected_response", text(&self.expected_response)),
            ("request", text(&self.request)),
            ("response", text(&self.response)),
            ("labeler", Cell::Text(Some(labeler.to_string()))),
            ("event_time", Cell::TimeUs(at_ms.saturating_mul(1_000))),
        ]
    }

    /// The example a label adds to a dataset: the request, and the expected
    /// answer (else, for an up-rated trace, its response). None without a
    /// request.
    pub fn example(&self) -> Option<Example> {
        let request = self.request.clone().filter(|r| !r.trim().is_empty())?;
        let expected = self
            .expected_response
            .clone()
            .filter(|e| !e.trim().is_empty())
            .or_else(|| {
                (self.rating == Rating::Up)
                    .then(|| self.response.clone())
                    .flatten()
            });
        Some(Example {
            request,
            expected_response: expected,
            source_trace_id: Some(self.trace_id.clone()),
            ..Default::default()
        })
    }
}

fn json_list(items: &[String]) -> Cell {
    if items.is_empty() {
        Cell::Text(None)
    } else {
        Cell::Text(Some(Value::from(items.to_vec()).to_string()))
    }
}

/// A dataset row with only `columns` (the evaluation columns the table
/// has), in a fixed order so every row of one table has the same columns.
pub fn example_row(e: &Example, columns: &[String]) -> Result<Row, AiError> {
    if e.request.trim().is_empty() || e.request.len() > MAX_TEXT {
        return Err(invalid(format!("request is 1 to {MAX_TEXT} bytes")));
    }
    let has = |c: &str| columns.iter().any(|x| x == c);
    let mut row: Row = vec![("request", Cell::Text(Some(e.request.clone())))];
    if has("expected_response") {
        row.push(("expected_response", text(&e.expected_response)));
    }
    if has("expected_facts") {
        row.push(("expected_facts", json_list(&e.expected_facts)));
    }
    if has("guidelines") {
        row.push(("guidelines", json_list(&e.guidelines)));
    }
    if has("source_trace_id") {
        row.push(("source_trace_id", text(&e.source_trace_id)));
    }
    Ok(row)
}

/// The labels of one trace (or all), newest first.
pub fn list_sql(table: &str, trace: Option<&str>, limit: u32) -> Result<String, AiError> {
    let filter = match trace {
        Some(t) => {
            let id = trace_id(t).ok_or_else(|| invalid("trace_id is 32 hex characters"))?;
            format!(" WHERE trace_id = '{id}'")
        }
        None => String::new(),
    };
    Ok(format!(
        "SELECT assessment_id, trace_id, rating, rationale, expected_response, request, response, \
         labeler, epoch_ms(event_time) AS at FROM {table}{filter} \
         ORDER BY event_time DESC LIMIT {limit}"
    ))
}

/// openapi TraceAssessment.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Assessment {
    pub assessment_id: String,
    pub trace_id: String,
    pub rating: String,
    pub rationale: Option<String>,
    pub expected_response: Option<String>,
    pub request: Option<String>,
    pub response: Option<String>,
    pub labeler: String,
    pub at: i64,
}

/// A label from a `list_sql` row (columns in its order).
pub fn assessment(row: &[Value]) -> Option<Assessment> {
    let s = |i: usize| row.get(i).and_then(Value::as_str).map(String::from);
    let at = match row.get(8) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(t)) => t.parse().unwrap_or(0),
        _ => 0,
    };
    Some(Assessment {
        assessment_id: s(0)?,
        trace_id: s(1)?,
        rating: s(2)?,
        rationale: s(3),
        expected_response: s(4),
        request: s(5),
        response: s(6),
        labeler: s(7).unwrap_or_default(),
        at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn req(v: Value) -> AssessmentRequest {
        serde_json::from_value(v).unwrap()
    }

    // covers("AC-AI17-06")
    #[test]
    fn a_label_is_one_assessments_row_and_maybe_an_example() {
        let r = req(
            json!({"trace_id": "4BF92F3577B34DA6A3CE929D0E0E4736", "rating": "up",
            "rationale": "right", "request": "total?", "response": "42"}),
        )
        .checked()
        .unwrap();
        let row = r.row("a1", "agent", "ann", 5);
        assert_eq!(row.len(), 10);
        assert_eq!(
            row[1].1,
            Cell::Text(Some("4bf92f3577b34da6a3ce929d0e0e4736".into()))
        );
        assert_eq!(row[9].1, Cell::TimeUs(5_000));
        let ex = r.example().unwrap();
        assert_eq!(ex.expected_response.as_deref(), Some("42"));
        let down = req(
            json!({"trace_id": "4bf92f3577b34da6a3ce929d0e0e4736", "rating": "down",
            "request": "total?", "response": "41"}),
        );
        assert_eq!(down.example().unwrap().expected_response, None);
        assert!(
            req(json!({"trace_id": "x", "rating": "up"}))
                .checked()
                .is_err()
        );
        assert!(
            req(json!({"trace_id": "4bf92f3577b34da6a3ce929d0e0e4736", "rating": "up"}))
                .example()
                .is_none()
        );
    }

    #[test]
    fn example_rows_keep_only_the_columns_the_table_has() {
        let e = Example {
            request: "q".into(),
            expected_response: Some("a".into()),
            expected_facts: vec!["f1".into()],
            ..Default::default()
        };
        let all: Vec<String> = [
            "request",
            "expected_response",
            "expected_facts",
            "guidelines",
            "source_trace_id",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let row = example_row(&e, &all).unwrap();
        assert_eq!(row.len(), 5);
        assert_eq!(row[2].1, Cell::Text(Some("[\"f1\"]".into())));
        assert_eq!(row[3].1, Cell::Text(None));
        let row = example_row(&e, &["request".to_string()]).unwrap();
        assert_eq!(row.len(), 1);
        assert!(example_row(&Example::default(), &all).is_err());
    }

    #[test]
    fn labels_are_read_by_checked_trace_id() {
        let sql = list_sql(
            "\"lake_main\".\"ai\".\"a\"",
            Some("4BF92F3577B34DA6A3CE929D0E0E4736"),
            10,
        )
        .unwrap();
        assert!(sql.contains("'4bf92f3577b34da6a3ce929d0e0e4736'") && sql.ends_with("LIMIT 10"));
        assert!(list_sql("t", Some("x' OR 1=1"), 10).is_err());
        let a = assessment(&[
            json!("a1"),
            json!("t1"),
            json!("up"),
            Value::Null,
            Value::Null,
            json!("q"),
            json!("r"),
            json!("ann"),
            json!("1700"),
        ])
        .unwrap();
        assert_eq!((a.at, a.request.as_deref()), (1700, Some("q")));
    }
}
