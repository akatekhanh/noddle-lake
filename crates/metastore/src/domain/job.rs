//! Jobs and their lifecycle (business-spec state_machine). Every transition is
//! a method; an illegal one is an error and leaves the job unchanged.

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use lake_kernel::domain::DomainError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub const ALL: [JobStatus; 5] = [
        JobStatus::Pending,
        JobStatus::Running,
        JobStatus::Succeeded,
        JobStatus::Failed,
        JobStatus::Cancelled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            JobStatus::Pending => "pending",
            JobStatus::Running => "running",
            JobStatus::Succeeded => "succeeded",
            JobStatus::Failed => "failed",
            JobStatus::Cancelled => "cancelled",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        JobStatus::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| DomainError::Invalid(format!("unknown job status {raw:?}")))
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Ingest,
    Transform,
    QualityScan,
    Sync,
    Export,
    /// One SQL statement run by a DuckDB worker as the run-as principal.
    Sql,
    /// Copy a lake table into the serving engine at a pinned snapshot.
    ServeCopy,
    /// Copy a lake table into an OLTP Postgres table at a pinned snapshot.
    SyncTable,
    /// Apply committed Postgres changes to a lake table (business-spec oltp).
    ChangeFeed,
    /// Create or drop the Postgres database behind a database instance.
    OltpProvision,
    /// Merge a batch of the platform's own records into a system table
    /// (business-spec system_catalog); queued by the scheduler only.
    SystemExport,
    /// Build a vector index from its source table's snapshot (business-spec
    /// ai.vector_search); queued by the vector index operations only.
    VectorSync,
    /// Append Kafka-protocol topics to a bronze table (business-spec
    /// streaming, ADR-031); a user kind, submitted with USE CONNECTION.
    StreamIngest,
    /// Remove a purged account's workspace from its data plane - managed
    /// prefixes and the serving database (agent.proto WorkspacePurge,
    /// ADR-039); queued by the account purge only.
    WorkspacePurge,
    /// Score an evaluation dataset against a serving endpoint and write the
    /// run's result table (business-spec ai.evaluation, phase 17); queued
    /// by createEvaluationRun only, run as its creator.
    Evaluation,
}

impl JobKind {
    /// The kinds openapi Job.kind lists.
    pub const ALL: [JobKind; 15] = [
        JobKind::Ingest,
        JobKind::Transform,
        JobKind::QualityScan,
        JobKind::Sync,
        JobKind::Export,
        JobKind::Sql,
        JobKind::ServeCopy,
        JobKind::SyncTable,
        JobKind::ChangeFeed,
        JobKind::OltpProvision,
        JobKind::SystemExport,
        JobKind::VectorSync,
        JobKind::StreamIngest,
        JobKind::WorkspacePurge,
        JobKind::Evaluation,
    ];

    /// Kinds a data-plane agent can run today; other kinds wait for their runner.
    pub const AGENT_KINDS: [JobKind; 10] = [
        JobKind::Sql,
        JobKind::ServeCopy,
        JobKind::SyncTable,
        JobKind::ChangeFeed,
        JobKind::OltpProvision,
        JobKind::SystemExport,
        JobKind::VectorSync,
        JobKind::StreamIngest,
        JobKind::WorkspacePurge,
        JobKind::Evaluation,
    ];

    /// Kinds only the service owning their record queues (createMart and
    /// refreshMart, the oltp operations, the system-table scheduler), after
    /// its own checks; submitJob refuses them (contracts/openapi.yaml
    /// submitJob, security review 2026-12-11 finding 1).
    pub fn is_internal(self) -> bool {
        matches!(
            self,
            JobKind::ServeCopy
                | JobKind::SyncTable
                | JobKind::ChangeFeed
                | JobKind::OltpProvision
                | JobKind::SystemExport
                | JobKind::VectorSync
                | JobKind::WorkspacePurge
                | JobKind::Evaluation
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Ingest => "ingest",
            JobKind::Transform => "transform",
            JobKind::QualityScan => "quality_scan",
            JobKind::Sync => "sync",
            JobKind::Export => "export",
            JobKind::Sql => "sql",
            JobKind::ServeCopy => "serve_copy",
            JobKind::SyncTable => "sync_table",
            JobKind::ChangeFeed => "change_feed",
            JobKind::OltpProvision => "oltp_provision",
            JobKind::SystemExport => "system_export",
            JobKind::VectorSync => "vector_sync",
            JobKind::StreamIngest => "stream_ingest",
            JobKind::WorkspacePurge => "workspace_purge",
            JobKind::Evaluation => "evaluation",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        JobKind::ALL
            .into_iter()
            .find(|k| k.as_str() == raw)
            .ok_or_else(|| DomainError::Invalid(format!("unknown job kind {raw:?}")))
    }
}

/// What a submitter asks for; `Job::submit` turns it into a pending job.
#[derive(Clone, Debug, PartialEq)]
pub struct NewJob {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub kind: JobKind,
    /// Becomes IS_OWNER and run-as.
    pub owner: String,
    pub payload: Value,
    pub max_attempts: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub kind: JobKind,
    pub status: JobStatus,
    pub owner: String,
    /// Table access during the run is checked as this principal (workspace_objects notes).
    pub run_as: String,
    pub payload: Value,
    pub attempt: i32,
    pub max_attempts: i32,
    pub claimed_by: Option<String>,
    pub lease_expires_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    /// Small summary an agent reported on completion (never table data).
    pub result: Option<Value>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    /// AI function counts of the current attempt (phase 14; counts only).
    pub ai_usage: Option<super::job_ai::AiUsage>,
}

impl Job {
    /// A new pending job (state_machine.initial); the submitter becomes IS_OWNER and run-as.
    pub fn submit(new: NewJob, now: DateTime<Utc>) -> Result<Self, DomainError> {
        if !(1..=100).contains(&new.max_attempts) {
            return Err(DomainError::Invalid(
                "max_attempts must be between 1 and 100".into(),
            ));
        }
        validate_payload(new.kind, &new.payload)?;
        Ok(Job {
            id: new.id,
            workspace_id: new.workspace_id,
            kind: new.kind,
            status: JobStatus::Pending,
            run_as: new.owner.clone(),
            owner: new.owner,
            payload: new.payload,
            attempt: 0,
            max_attempts: new.max_attempts,
            claimed_by: None,
            lease_expires_at: None,
            error: None,
            result: None,
            created_at: now,
            finished_at: None,
            ai_usage: None,
        })
    }

    fn require(&self, action: &'static str, from: &[JobStatus]) -> Result<(), DomainError> {
        if from.contains(&self.status) {
            Ok(())
        } else {
            Err(DomainError::IllegalTransition {
                action,
                from: self.status.as_str().to_string(),
            })
        }
    }

    /// claim_job: pending -> running; at most one agent holds a job.
    pub fn claim(&mut self, agent: &str, lease_until: DateTime<Utc>) -> Result<(), DomainError> {
        self.require("claim", &[JobStatus::Pending])?;
        if self.attempt >= self.max_attempts {
            return Err(DomainError::Invalid("job has no attempts left".into()));
        }
        self.status = JobStatus::Running;
        self.claimed_by = Some(agent.to_string());
        self.lease_expires_at = Some(lease_until);
        self.attempt += 1;
        Ok(())
    }

    /// complete_job: running -> succeeded.
    pub fn complete(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.require("complete", &[JobStatus::Running])?;
        self.status = JobStatus::Succeeded;
        self.finished_at = Some(now);
        Ok(())
    }

    /// fail_job: running -> failed.
    pub fn fail(&mut self, error: &str, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.require("fail", &[JobStatus::Running])?;
        self.status = JobStatus::Failed;
        self.error = Some(error.to_string());
        self.finished_at = Some(now);
        Ok(())
    }

    /// requeue_job: running -> pending; keeps the attempt count (lease expiry).
    pub fn requeue(&mut self) -> Result<(), DomainError> {
        self.require("requeue", &[JobStatus::Running])?;
        self.status = JobStatus::Pending;
        self.claimed_by = None;
        self.lease_expires_at = None;
        Ok(())
    }

    /// The agent reported a failure: a retryable one goes back to pending
    /// while attempts remain (requeue_job), anything else is final (fail_job).
    pub fn fail_or_retry(
        &mut self,
        error: &str,
        retryable: bool,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if retryable && self.status == JobStatus::Running && self.attempt < self.max_attempts {
            self.requeue()?;
            self.error = Some(error.to_string());
            return Ok(());
        }
        self.fail(error, now)
    }

    /// The lease ran out: back to pending keeping the attempt count, or
    /// failed when no attempts remain (state_machine.invariants).
    pub fn expire_lease(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        let held_by = self.claimed_by.clone().unwrap_or_default();
        self.fail_or_retry(&format!("lease of agent {held_by} expired"), true, now)
    }

    /// Whether `agent` holds this job's lease right now.
    pub fn held_by(&self, agent: &str) -> bool {
        self.status == JobStatus::Running && self.claimed_by.as_deref() == Some(agent)
    }

    /// cancel_job: pending or running -> cancelled.
    pub fn cancel(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.require("cancel", &[JobStatus::Pending, JobStatus::Running])?;
        self.status = JobStatus::Cancelled;
        self.finished_at = Some(now);
        Ok(())
    }
}

/// The payload fields an agent kind needs: (text fields, integer fields).
fn required_fields(kind: JobKind) -> (&'static [&'static str], &'static [&'static str]) {
    match kind {
        JobKind::Sql => (&["catalog", "sql"], &[]),
        JobKind::ServeCopy => (
            &["mart_id", "source_table", "target_table"],
            &["snapshot_id"],
        ),
        JobKind::SyncTable => (
            &[
                "synced_table_id",
                "catalog",
                "source_table",
                "source_table_id",
                "database",
                "target_table",
            ],
            &["snapshot_id"],
        ),
        JobKind::ChangeFeed => (
            &[
                "change_feed_id",
                "catalog",
                "database",
                "source_table",
                "target_table",
                "slot_name",
            ],
            &[],
        ),
        JobKind::OltpProvision => (&["instance_id", "database"], &[]),
        JobKind::SystemExport => (&["system_table"], &["from_cursor", "to_cursor"]),
        JobKind::VectorSync => (&["index_id", "catalog", "source_table"], &["snapshot_id"]),
        JobKind::WorkspacePurge => (&["account_id", "workspace_id"], &[]),
        JobKind::Evaluation => (&["evaluation_run_id", "catalog", "source_table"], &[]),
        _ => (&[], &[]),
    }
}

/// Agent kinds carry the fields their runner needs (a `sql` job its catalog
/// and statement, a copy its pinned snapshot); other kinds are free-form.
fn validate_payload(kind: JobKind, payload: &Value) -> Result<(), DomainError> {
    if kind == JobKind::StreamIngest {
        return super::stream::StreamIngest::parse(payload).map(|_| ());
    }
    let (texts, ints) = required_fields(kind);
    let text_ok = |key: &&str| {
        payload
            .get(*key)
            .and_then(Value::as_str)
            .is_some_and(|v| !v.is_empty())
    };
    let int_ok = |key: &&str| payload.get(*key).and_then(Value::as_i64).is_some();
    if texts.iter().all(text_ok) && ints.iter().all(int_ok) {
        return Ok(());
    }
    let mut names: Vec<&str> = texts.to_vec();
    names.extend_from_slice(ints);
    Err(DomainError::Invalid(format!(
        "a {} job needs payload.{}",
        kind.as_str(),
        names.join(", payload.")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        let new = NewJob {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            kind: JobKind::Transform,
            owner: "alice".into(),
            payload: Value::Null,
            max_attempts: 2,
        };
        Job::submit(new, Utc::now()).unwrap()
    }

    #[test]
    fn happy_path_and_illegal_transitions() {
        let mut j = job();
        assert!(j.complete(Utc::now()).is_err());
        j.claim("agent-1", Utc::now()).unwrap();
        assert!(
            j.claim("agent-2", Utc::now()).is_err(),
            "a running job cannot be claimed twice"
        );
        j.requeue().unwrap();
        assert_eq!(j.attempt, 1, "lease expiry keeps the attempt count");
        j.claim("agent-2", Utc::now()).unwrap();
        j.fail("boom", Utc::now()).unwrap();
        assert!(j.cancel(Utc::now()).is_err(), "terminal states are final");
    }

    #[test]
    fn retries_stop_at_max_attempts() {
        let mut j = job();
        j.claim("a", Utc::now()).unwrap();
        j.requeue().unwrap();
        j.claim("a", Utc::now()).unwrap();
        j.requeue().unwrap();
        assert!(j.claim("a", Utc::now()).is_err());
    }

    #[test]
    fn retryable_failures_and_expired_leases_keep_attempts() {
        let mut j = job();
        j.claim("a", Utc::now()).unwrap();
        j.fail_or_retry("flaky", true, Utc::now()).unwrap();
        assert_eq!((j.status, j.attempt), (JobStatus::Pending, 1));
        j.claim("b", Utc::now()).unwrap();
        assert!(j.held_by("b") && !j.held_by("a"));
        j.expire_lease(Utc::now()).unwrap();
        assert_eq!(j.status, JobStatus::Failed, "the last attempt is final");
    }

    #[test]
    fn agent_kinds_need_their_payload() {
        let mut new = NewJob {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            kind: JobKind::Sql,
            owner: "alice".into(),
            payload: serde_json::json!({ "catalog": "c" }),
            max_attempts: 1,
        };
        assert!(Job::submit(new.clone(), Utc::now()).is_err());
        new.payload = serde_json::json!({ "catalog": "c", "sql": "SELECT 1" });
        assert!(Job::submit(new, Utc::now()).is_ok());
    }

    #[test]
    fn workspace_purge_is_an_internal_agent_kind() {
        assert_eq!(
            JobKind::parse("workspace_purge").unwrap(),
            JobKind::WorkspacePurge
        );
        assert!(JobKind::WorkspacePurge.is_internal());
        assert!(JobKind::AGENT_KINDS.contains(&JobKind::WorkspacePurge));
    }

    #[test]
    fn internal_kinds_are_the_record_owned_ones() {
        let internal: Vec<_> = JobKind::ALL
            .into_iter()
            .filter(|k| k.is_internal())
            .map(JobKind::as_str)
            .collect();
        assert_eq!(
            internal,
            [
                "serve_copy",
                "sync_table",
                "change_feed",
                "oltp_provision",
                "system_export",
                "vector_sync",
                "workspace_purge",
                "evaluation"
            ]
        );
    }

    #[test]
    fn cancel_from_pending_or_running() {
        let mut j = job();
        j.cancel(Utc::now()).unwrap();
        assert_eq!(j.status, JobStatus::Cancelled);
        let mut j = job();
        j.claim("a", Utc::now()).unwrap();
        j.cancel(Utc::now()).unwrap();
        assert!(j.status.is_terminal());
    }
}
