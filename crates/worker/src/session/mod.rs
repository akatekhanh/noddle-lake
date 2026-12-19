//! Builds a DuckDB session for one job: lockdown (R-08), extensions, a
//! connection-scoped catalog secret and the Iceberg REST ATTACH (R-02).
//! DuckDB is the adapter here; the ordering lives in `plan`, the settings in
//! `lockdown`.

pub mod lockdown;
pub mod plan;

use crate::ai_sql::{self, AiRuntime};
use crate::catalog::AttachSpec;
use lockdown::LockdownPolicy;
use plan::{Paths, Step, StepKind};
use std::sync::Arc;

/// What happened to one optional step that DuckDB rejected.
#[derive(Clone, Debug, PartialEq)]
pub struct Skipped {
    pub label: String,
    pub error: String,
}

#[derive(Debug, thiserror::Error)]
#[error("session step {label} failed: {error}")]
pub struct SessionError {
    pub label: String,
    pub error: String,
}

/// An attached, locked-down DuckDB connection.
pub struct Session {
    pub conn: duckdb::Connection,
    pub alias: String,
    /// Optional lockdown settings this DuckDB build refused.
    pub skipped: Vec<Skipped>,
    /// The AI functions' runtime, when registered (phase 14).
    pub ai: Option<Arc<AiRuntime>>,
}

pub struct SessionBuilder {
    /// Prefixes reachable once external access is off.
    allowed: Vec<String>,
    /// Lockdown settings dropped for diagnostics.
    without: Vec<String>,
    spec: AttachSpec,
    paths: Paths,
    ai: Option<Arc<AiRuntime>>,
}

impl SessionBuilder {
    /// Starts from the strict policy, allowing the catalog endpoint and
    /// `storage_prefix` (e.g. `s3://` or `s3://lake/`) once external access is off.
    pub fn new(spec: AttachSpec, storage_prefix: &str) -> Self {
        let allowed = vec![format!("{}/", spec.endpoint), storage_prefix.to_string()];
        Self {
            allowed,
            without: vec![],
            spec,
            paths: Paths::default(),
            ai: None,
        }
    }

    /// Register the AI functions on every session (phase 14).
    pub fn ai(mut self, runtime: Option<Arc<AiRuntime>>) -> Self {
        self.ai = runtime;
        self
    }

    /// Keeps one more local directory reachable (e.g. a serve-copy export dir).
    pub fn allow_directory(mut self, dir: &str) -> Self {
        self.allowed.push(format!("{}/", dir.trim_end_matches('/')));
        self
    }

    /// Drops one lockdown setting (diagnostics; see `LockdownPolicy::without`).
    pub fn without_setting(mut self, name: &str) -> Self {
        self.without.push(name.to_string());
        self
    }

    fn policy(&self) -> LockdownPolicy {
        let mut policy = LockdownPolicy::strict(self.allowed.clone());
        for name in &self.without {
            policy = policy.without(name);
        }
        policy
    }

    pub fn extension_dir(mut self, dir: Option<String>) -> Self {
        self.paths.extension_dir = dir;
        self
    }

    pub fn temp_dir(mut self, dir: Option<String>) -> Self {
        self.paths.temp_dir = dir;
        self
    }

    /// The job's compute limits (`threads`, `memory_limit`).
    pub fn limits(mut self, threads: Option<u32>, memory_limit: Option<String>) -> Self {
        self.paths.threads = threads;
        self.paths.memory_limit = memory_limit;
        self
    }

    pub fn steps(&self) -> Vec<Step> {
        plan::plan(&self.policy(), &self.spec, &self.paths)
    }

    /// Opens an in-memory database and runs the plan.
    pub fn build(&self) -> Result<Session, SessionError> {
        let fail = |label: &str, e: &dyn std::fmt::Display| SessionError {
            label: label.into(),
            error: e.to_string(),
        };
        let conn = duckdb::Connection::open_in_memory().map_err(|e| fail("open", &e))?;
        if let Some(rt) = &self.ai {
            ai_sql::register(&conn, rt.clone()).map_err(|e| fail("ai_functions", &e))?;
        }
        let mut skipped = vec![];
        for step in self.steps() {
            if let Err(e) = conn.execute_batch(&step.sql) {
                // Never echo the statement: a secret step carries the token.
                let msg = self.spec.redact(&e.to_string());
                match step.kind {
                    StepKind::Lockdown { required: false } => skipped.push(Skipped {
                        label: step.label,
                        error: msg,
                    }),
                    _ => {
                        return Err(SessionError {
                            label: step.label,
                            error: msg,
                        });
                    }
                }
            }
        }
        Ok(Session {
            conn,
            alias: self.spec.alias.clone(),
            skipped,
            ai: self.ai.clone(),
        })
    }
}
