//! Evaluation jobs (phase 17, business-spec ai.evaluation): the worker
//! runs the spec (JobSpec.sql) with the job's AI access and ends with one
//! `evaluation` line of counts. Only counts pass into the CompleteJob
//! summary (M1) - per-scorer passed, failed and skipped, rows and failed
//! rows - whatever else a line might carry.

use serde_json::{Map, Value, json};

/// lake-worker's final line of an evaluation run.
pub const EVALUATION_EVENT: &str = "evaluation";
/// Set on the worker process to run its spec as an evaluation.
pub const EVALUATION_ENV: &str = "LAKE_EVALUATION";

fn scorer_name_ok(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// The job summary of an `evaluation` line: counts only; None for any
/// other line.
pub fn summary(line: &Value) -> Option<Value> {
    if line["event"] != EVALUATION_EVENT {
        return None;
    }
    let n = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
    let mut scorers = Map::new();
    for (name, c) in line["scorers"].as_object().into_iter().flatten().take(20) {
        if scorer_name_ok(name) {
            scorers.insert(
                name.clone(),
                json!({"passed": n(c, "passed"), "failed": n(c, "failed"), "skipped": n(c, "skipped")}),
            );
        }
    }
    Some(json!({
        "kind": "evaluation",
        "rows": n(line, "rows"),
        "failed_rows": n(line, "failed_rows"),
        "scorers": scorers,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers("AC-AI17-05")
    #[test]
    fn the_summary_keeps_per_scorer_counts_only() {
        let line = json!({"event": "evaluation", "rows": 3, "failed_rows": 1,
            "answer": "SECRET", "scorers": {
                "correctness": {"passed": 2, "failed": 1, "skipped": 0, "rationale": "SECRET"},
                "Bad Name": {"passed": 9}}});
        let s = summary(&line).unwrap();
        assert_eq!(s["rows"], 3);
        assert_eq!(
            s["scorers"]["correctness"],
            json!({"passed": 2, "failed": 1, "skipped": 0})
        );
        assert!(s["scorers"].get("Bad Name").is_none());
        assert!(!s.to_string().contains("SECRET"));
        assert!(summary(&json!({"event": "done"})).is_none());
    }
}
