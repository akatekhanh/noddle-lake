//! AI functions in SQL (phase 14, business-spec ai.ai_functions):
//! ai_query, the task functions (ai_gen, ai_classify, ai_extract,
//! ai_summarize, ai_translate, ai_mask, ai_similarity,
//! ai_analyze_sentiment, ai_fix_grammar) and the vector_search() relation,
//! for every DuckDB engine of the data plane - the query gateway's SQL
//! warehouses and job workers alike.
//!
//! Calls go to the data plane's AI gateway with the statement principal's
//! data token: the gateway checks CAN_QUERY (SELECT for an index), applies
//! rate limits and guardrails and reports usage. Prompts and answers never
//! reach the control plane (M2).
//!
//! Use: build an [`AiRuntime`] per statement (or job), [`register`] it on
//! the connection, and run [`prepare`]d SQL.
//!
//! Layout: `spec` (task instructions, pure), `options` (ai_query's
//! options), `error`, `transport` (the gateway port and its HTTP adapter),
//! `runtime` (guard, batching, concurrency, retries), `functions` (DuckDB
//! scalar functions), `columns` (Arrow in/out), `rewrite` and `vector`
//! (what runs before the engine).

mod columns;
pub mod error;
pub mod functions;
pub mod options;
pub mod rewrite;
pub mod runtime;
pub mod spec;
pub mod transport;
pub mod vector;

#[cfg(test)]
mod tests;

pub use error::{AiError, Code, public};
pub use functions::register;
pub use rewrite::{mentions_ai, mentions_task_function};
pub use runtime::{AiLimits, AiRuntime, Progress};
pub use spec::AiDefaults;
pub use transport::{AiTransport, HttpTransport, Unconfigured};

/// The statement as the engine runs it (see `rewrite`).
pub fn prepare(sql: &str, runtime: &AiRuntime) -> Result<String, AiError> {
    rewrite::prepare(sql, runtime)
}

/// A job worker's AI settings from its environment (the agent sets them):
/// `LAKE_AI_GATEWAY_URL`, `LAKE_AI_TOKEN` (a data token of the job's
/// run-as principal, never printed), `LAKE_AI_DEFAULTS` (the workspace's
/// AiFunctionSettings JSON), `LAKE_AI_MAX_ROWS`, `LAKE_AI_CONCURRENCY`.
#[derive(Clone, PartialEq, Eq)]
pub struct AiConfig {
    pub gateway_url: Option<String>,
    pub token: Option<String>,
    pub defaults: AiDefaults,
    pub limits: AiLimits,
}

impl std::fmt::Debug for AiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiConfig")
            .field("gateway_url", &self.gateway_url)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("defaults", &self.defaults)
            .field("limits", &self.limits)
            .finish()
    }
}

fn positive(raw: Option<String>, name: &str, default: u64) -> Result<u64, String> {
    match raw.filter(|v| !v.trim().is_empty()) {
        None => Ok(default),
        Some(v) => v
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("invalid value for {name}: a positive integer")),
    }
}

impl AiConfig {
    pub fn from_env(env: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let get = |k: &str| env(k).filter(|v| !v.trim().is_empty());
        let defaults = match get("LAKE_AI_DEFAULTS") {
            None => AiDefaults::default(),
            Some(raw) => serde_json::from_str(&raw).map_err(|_| {
                "invalid value for LAKE_AI_DEFAULTS: AiFunctionSettings JSON".to_string()
            })?,
        };
        let max_rows = positive(
            get("LAKE_AI_MAX_ROWS"),
            "LAKE_AI_MAX_ROWS",
            AiLimits::JOB.max_rows,
        )?;
        let concurrency = positive(
            get("LAKE_AI_CONCURRENCY"),
            "LAKE_AI_CONCURRENCY",
            AiLimits::JOB.concurrency as u64,
        )?;
        Ok(Self {
            gateway_url: get("LAKE_AI_GATEWAY_URL"),
            token: get("LAKE_AI_TOKEN"),
            defaults,
            limits: AiLimits {
                max_rows,
                concurrency: usize::try_from(concurrency.min(64)).unwrap_or(8),
            },
        })
    }

    /// The job's runtime: functions fail with FAILED_PRECONDITION when the
    /// gateway or the token is missing.
    pub fn runtime(&self) -> Result<AiRuntime, String> {
        let transport: std::sync::Arc<dyn AiTransport> = match (&self.gateway_url, &self.token) {
            (Some(url), Some(_)) => std::sync::Arc::new(HttpTransport::new(url)?),
            _ => std::sync::Arc::new(Unconfigured),
        };
        let token = self.token.clone().unwrap_or_default();
        Ok(AiRuntime::new(
            transport,
            &token,
            self.defaults.clone(),
            self.limits,
        ))
    }
}
