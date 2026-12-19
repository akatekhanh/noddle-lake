//! Evaluation scoring (phase 17, business-spec ai.evaluation): scorers
//! (openapi EvaluationScorer), one example (EvaluationExample), the
//! deterministic assertions, and (`judges`) the LLM judges' prompts and
//! verdicts. Pure: the application calls the candidate and the judge.

pub mod judges;

use serde::{Deserialize, Serialize};

use super::AiError;

/// Most scorers of one request.
pub const MAX_SCORERS: usize = 20;
/// Most bytes of a request, an expected answer or a response a scorer reads.
pub const MAX_TEXT: usize = 64 * 1024;

/// What a scorer checks.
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

/// One scorer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scorer {
    #[serde(rename = "type")]
    pub kind: ScorerType,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub guidelines: Vec<String>,
}

impl Scorer {
    /// Its name, else its type.
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.kind.as_str().to_string()
        } else {
            self.name.trim().to_string()
        }
    }
}

/// One example (a dataset row).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Example {
    pub request: String,
    #[serde(default)]
    pub expected_response: Option<String>,
    #[serde(default)]
    pub expected_facts: Vec<String>,
    #[serde(default)]
    pub guidelines: Vec<String>,
    #[serde(default)]
    pub source_trace_id: Option<String>,
}

/// One scorer's verdict (openapi EvaluationScore); `passed` None = skipped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Verdict {
    pub scorer: String,
    pub passed: Option<bool>,
    pub rationale: Option<String>,
}

impl Verdict {
    pub fn new(scorer: &Scorer, passed: Option<bool>, rationale: impl Into<String>) -> Self {
        Self {
            scorer: scorer.label(),
            passed,
            rationale: Some(rationale.into()),
        }
    }
}

/// What the candidate answered, as the scorers see it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub response: Option<String>,
    pub error: Option<String>,
    pub latency_ms: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// What the agent's tools retrieved (empty for a plain model).
    pub context: String,
}

/// Check a request's scorers and example.
pub fn check(scorers: &[Scorer], example: &Example, judge: Option<&str>) -> Result<(), AiError> {
    let invalid = |m: &str| AiError::Invalid(format!("INVALID_PARAMETER_VALUE: {m}"));
    if scorers.is_empty() || scorers.len() > MAX_SCORERS {
        return Err(invalid("1 to 20 scorers"));
    }
    if example.request.trim().is_empty() || example.request.len() > MAX_TEXT {
        return Err(invalid("example.request is 1 to 65536 bytes"));
    }
    if judge.is_none() && scorers.iter().any(|s| s.kind.is_judge()) {
        return Err(invalid("an LLM judge scorer needs judge_endpoint"));
    }
    Ok(())
}

/// A deterministic scorer's verdict (None for a judge).
pub fn assertion(scorer: &Scorer, a: &Answer) -> Option<Verdict> {
    if scorer.kind.is_judge() {
        return None;
    }
    let Some(response) = a.response.as_deref() else {
        let why = a.error.as_deref().unwrap_or("no answer");
        return Some(Verdict::new(
            scorer,
            Some(false),
            format!("the candidate failed: {why}"),
        ));
    };
    let value = scorer.value.as_deref().unwrap_or_default();
    let limit = scorer.limit.unwrap_or(0);
    Some(match scorer.kind {
        ScorerType::Contains => {
            let found = response.to_lowercase().contains(&value.to_lowercase());
            let how = if found {
                "contains"
            } else {
                "does not contain"
            };
            Verdict::new(scorer, Some(found), format!("the answer {how} {value:?}"))
        }
        ScorerType::Regex => match regex::RegexBuilder::new(value).size_limit(1 << 20).build() {
            Ok(re) => {
                let m = re.is_match(response);
                let how = if m { "matches" } else { "does not match" };
                Verdict::new(scorer, Some(m), format!("the answer {how} /{value}/"))
            }
            Err(_) => Verdict::new(
                scorer,
                None,
                "the pattern is not a valid regular expression",
            ),
        },
        ScorerType::JsonValid => {
            let ok = serde_json::from_str::<serde_json::Value>(response.trim()).is_ok();
            let how = if ok { "is" } else { "is not" };
            Verdict::new(scorer, Some(ok), format!("the answer {how} valid JSON"))
        }
        ScorerType::Latency => Verdict::new(
            scorer,
            Some(a.latency_ms <= limit),
            format!("{} ms against a limit of {limit} ms", a.latency_ms),
        ),
        ScorerType::TokenBudget => {
            let used = a.input_tokens + a.output_tokens;
            Verdict::new(
                scorer,
                Some(used <= limit),
                format!("{used} tokens against a budget of {limit}"),
            )
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
