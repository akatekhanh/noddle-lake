//! AI function counts of a sql job (phase 14, batch inference;
//! agent.proto AiUsage, openapi JobAiUsage). Counts only (M1): never a
//! prompt, an answer or a row value - these four numbers are all the
//! control plane keeps of a job's AI calls.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Rows sent to AI functions, rows that ended with an error, calls made
/// and tokens reported, for one attempt of a job.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiUsage {
    #[serde(default)]
    pub rows: u64,
    #[serde(default)]
    pub failed_rows: u64,
    #[serde(default)]
    pub calls: u64,
    #[serde(default)]
    pub tokens: u64,
}

impl AiUsage {
    /// The counts in a completion summary's `ai` object
    /// (CompleteJob.result_json); None when it has none. Only the four
    /// counts are read; anything else in the object is ignored.
    pub fn from_summary(result: &Value) -> Option<Self> {
        let ai = result.get("ai")?.as_object()?;
        let n = |k: &str| ai.get(k).and_then(Value::as_u64).unwrap_or(0);
        Some(AiUsage {
            rows: n("rows"),
            failed_rows: n("failed_rows"),
            calls: n("calls"),
            tokens: n("tokens"),
        })
    }

    /// As stored (jobs.ai_usage); an unreadable value reads as none.
    pub fn from_stored(value: Option<Value>) -> Option<Self> {
        value.and_then(|v| serde_json::from_value(v).ok())
    }
}

/// Whether a sql statement may call an AI function or vector_search - the
/// cheap text check of lake-worker's `ai_sql::mentions_ai`. A false
/// positive only mints a token the job never uses.
pub fn mentions_ai(sql: &str) -> bool {
    let s = sql.to_ascii_lowercase();
    s.contains("ai_") || s.contains("vector_search")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_only_the_counts_of_a_summary() {
        let summary = json!({ "kind": "sql", "ai": { "rows": 3, "failed_rows": 1, "calls": 2, "tokens": 40, "prompt": "x" } });
        let usage = AiUsage::from_summary(&summary).unwrap();
        assert_eq!(
            usage,
            AiUsage {
                rows: 3,
                failed_rows: 1,
                calls: 2,
                tokens: 40
            }
        );
        assert!(!serde_json::to_string(&usage).unwrap().contains("prompt"));
        assert_eq!(AiUsage::from_summary(&json!({ "kind": "sql" })), None);
        assert_eq!(AiUsage::from_stored(Some(json!("odd"))), None);
    }

    #[test]
    fn spots_ai_functions_cheaply() {
        assert!(mentions_ai("SELECT AI_QUERY('chat', t) FROM x"));
        assert!(mentions_ai(
            "SELECT * FROM vector_search(index => 'i', query => 'q')"
        ));
        assert!(!mentions_ai("SELECT 1"));
    }
}
