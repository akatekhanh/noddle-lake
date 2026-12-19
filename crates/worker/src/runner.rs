//! Executes a job on a ready session and maps failures into `JobError`, so a
//! `RetryStrategy` can decide what to do. Rows are buffered per attempt and
//! reach the sink only when the attempt succeeds (no duplicates on retry).

use crate::output::{Memory, ResultSink, value};
use crate::retry::RetryStrategy;
use crate::session::{Session, SessionError};
use serde_json::{Map, json};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum JobError {
    /// The catalog rejected the commit: someone else committed first.
    #[error("commit conflict: {0}")]
    CommitConflict(String),
    /// The engine or a service it called failed in a way a later attempt
    /// may not: a commit DuckDB could not complete (TransactionContext
    /// Error), a catalog or storage call that timed out or answered 5xx.
    /// Not retried inside this run (only conflicts are, ADR-006); the
    /// control plane retries the job with its remaining attempts.
    #[error("job failed: {0}")]
    Transient(String),
    /// Anything else in the job's SQL.
    #[error("job failed: {0}")]
    Failed(String),
    /// The session could not be built (lockdown, extensions, ATTACH).
    #[error("{0}")]
    Session(String),
}

impl JobError {
    /// Pure classification of a DuckDB error message.
    pub fn classify(msg: &str) -> Self {
        let m = msg.to_ascii_lowercase();
        let conflict = [
            "commitfailed",
            "commit failed",
            "http 409",
            "409 conflict",
            "(409)",
            "status 409",
            "conflict",
        ]
        .iter()
        .any(|needle| m.contains(needle));
        if conflict {
            Self::CommitConflict(msg.to_string())
        } else if is_transient(&m) {
            Self::Transient(msg.to_string())
        } else {
            Self::Failed(msg.to_string())
        }
    }

    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::CommitConflict(_))
    }
}

/// Engine failures a fresh attempt can get past (`m` lower-cased).
fn is_transient(m: &str) -> bool {
    [
        // DuckDB's commit-time error class: the catalog or storage did not
        // take the commit (a commit racing another job on the agent, a
        // catalog call that failed).
        "transactioncontext error",
        "http 500",
        "http 502",
        "http 503",
        "http 504",
        "serviceunavailableexception",
        "servererrorexception",
        "temporarily_unavailable",
        "timed out",
        "connection refused",
        "connection reset",
    ]
    .iter()
    .any(|needle| m.contains(needle))
}

impl From<SessionError> for JobError {
    fn from(e: SessionError) -> Self {
        Self::Session(e.to_string())
    }
}

/// The SQL of one job.
#[derive(Clone, Debug)]
pub struct Job {
    pub statements: Vec<String>,
    /// One transaction around all statements = one Iceberg commit.
    pub transaction: bool,
}

/// Called once per attempt just before COMMIT (transaction jobs only).
pub type CommitHook<'a> = &'a dyn Fn(u32);

/// Runs every statement once. Rows go to `buf`.
pub fn run_once(
    session: &Session,
    job: &Job,
    attempt: u32,
    buf: &mut Memory,
    hook: Option<CommitHook<'_>>,
) -> Result<(), JobError> {
    let conn = &session.conn;
    let exec = |sql: &str| {
        conn.execute_batch(sql)
            .map_err(|e| JobError::classify(&e.to_string()))
    };
    if job.transaction {
        exec("BEGIN TRANSACTION")?;
    }
    let body = (|| {
        for (i, sql) in job.statements.iter().enumerate() {
            match &session.ai {
                Some(ai) => {
                    ai.begin_statement();
                    let sql = crate::ai_sql::prepare(sql, ai)
                        .map_err(|e| JobError::Failed(e.to_string()))?;
                    query(conn, i, &sql, buf)?;
                }
                None => query(conn, i, sql, buf)?,
            }
        }
        if job.transaction {
            if let Some(h) = hook {
                h(attempt);
            }
            exec("COMMIT")?;
        }
        Ok(())
    })();
    if body.is_err() && job.transaction {
        let _ = conn.execute_batch("ROLLBACK");
    }
    if let Some(ai) = session.ai.as_ref().filter(|ai| ai.progress().calls > 0) {
        buf.event("ai_usage", json!(ai.progress()));
    }
    body
}

fn query(conn: &duckdb::Connection, i: usize, sql: &str, buf: &mut Memory) -> Result<(), JobError> {
    let err = |e: duckdb::Error| JobError::classify(&e.to_string());
    let mut stmt = conn.prepare(sql).map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    let names = rows.as_ref().map(|s| s.column_names()).unwrap_or_default();
    while let Some(row) = rows.next().map_err(err)? {
        let mut obj = Map::new();
        for (c, name) in names.iter().enumerate() {
            obj.insert(name.clone(), value::to_json(row.get(c).map_err(err)?));
        }
        buf.row(i, obj);
    }
    Ok(())
}

/// Runs the job with a fresh session per attempt until it succeeds or the
/// strategy gives up. Returns the number of attempts used.
pub fn run_with_retry<F>(
    build: F,
    job: &Job,
    strategy: &dyn RetryStrategy,
    sink: &mut dyn ResultSink,
    hook: Option<CommitHook<'_>>,
) -> Result<u32, JobError>
where
    F: Fn() -> Result<Session, SessionError>,
{
    let mut attempt = 1;
    loop {
        let mut buf = Memory::default();
        let result = build().map_err(JobError::from).and_then(|session| {
            for s in &session.skipped {
                sink.event(
                    "lockdown_skipped",
                    json!({ "setting": s.label, "error": s.error }),
                );
            }
            run_once(&session, job, attempt, &mut buf, hook)
        });
        for (name, detail) in buf.events.drain(..) {
            sink.event(&name, detail);
        }
        match result {
            Ok(()) => {
                for (i, row) in buf.rows {
                    sink.row(i, row);
                }
                sink.event("done", json!({ "attempts": attempt }));
                return Ok(attempt);
            }
            Err(e) => match strategy.next_delay(attempt, &e) {
                Some(delay) => {
                    sink.event("retry", json!({ "attempt": attempt, "error": e.to_string(), "delay_ms": delay.as_millis() as u64 }));
                    std::thread::sleep(delay);
                    attempt += 1;
                }
                None => return Err(e),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_commit_time_and_dependency_failures_as_transient() {
        for msg in [
            "TransactionContext Error: Failed to commit: Request to 'http://x/v1/t' returned HTTP 503",
            "TransactionContext Error: Failed to commit: ServerErrorException",
            "IO Error: Request to 'http://x/tables/t' returned HTTP 504",
            "HTTP Error: operation timed out",
        ] {
            let e = JobError::classify(msg);
            assert!(matches!(e, JobError::Transient(_)), "{msg}");
            // Retried by the control plane, not inside this run.
            assert!(!e.is_retryable(), "{msg}");
        }
        let lost_race = "TransactionContext Error: Catalog write-write conflict on create";
        assert!(JobError::classify(lost_race).is_retryable());
        for msg in ["Binder Error: column x not found", "HTTP 403"] {
            assert!(
                matches!(JobError::classify(msg), JobError::Failed(_)),
                "{msg}"
            );
        }
    }

    #[test]
    fn classifies_commit_conflicts() {
        for msg in [
            "HTTP Error: CommitFailedException: Requirement failed: branch main has changed",
            "Request to 'http://x/tables/t' returned HTTP 409",
            "IO Error: Conflict while committing",
        ] {
            assert!(JobError::classify(msg).is_retryable(), "{msg}");
        }
        for msg in [
            "Parser Error: syntax error at or near \"SELEC\"",
            "Catalog Error: Table t does not exist",
            "HTTP 403",
        ] {
            assert!(!JobError::classify(msg).is_retryable(), "{msg}");
        }
    }
}
