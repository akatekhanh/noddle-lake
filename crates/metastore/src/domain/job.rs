//! Jobs and their lifecycle (business-spec state_machine). Every transition is
//! a method; an illegal one is an error and leaves the job unchanged.

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::DomainError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobStatus {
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
        [
            JobStatus::Pending,
            JobStatus::Running,
            JobStatus::Succeeded,
            JobStatus::Failed,
            JobStatus::Cancelled,
        ]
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
}

impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Ingest => "ingest",
            JobKind::Transform => "transform",
            JobKind::QualityScan => "quality_scan",
            JobKind::Sync => "sync",
            JobKind::Export => "export",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        [
            JobKind::Ingest,
            JobKind::Transform,
            JobKind::QualityScan,
            JobKind::Sync,
            JobKind::Export,
        ]
        .into_iter()
        .find(|k| k.as_str() == raw)
        .ok_or_else(|| DomainError::Invalid(format!("unknown job kind {raw:?}")))
    }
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
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl Job {
    /// A new pending job (state_machine.initial); the submitter becomes IS_OWNER and run-as.
    pub fn submit(
        id: Uuid,
        workspace_id: Uuid,
        kind: JobKind,
        owner: &str,
        payload: Value,
        max_attempts: i32,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if !(1..=100).contains(&max_attempts) {
            return Err(DomainError::Invalid(
                "max_attempts must be between 1 and 100".into(),
            ));
        }
        Ok(Job {
            id,
            workspace_id,
            kind,
            status: JobStatus::Pending,
            owner: owner.to_string(),
            run_as: owner.to_string(),
            payload,
            attempt: 0,
            max_attempts,
            claimed_by: None,
            lease_expires_at: None,
            error: None,
            created_at: now,
            finished_at: None,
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

    /// cancel_job: pending or running -> cancelled.
    pub fn cancel(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.require("cancel", &[JobStatus::Pending, JobStatus::Running])?;
        self.status = JobStatus::Cancelled;
        self.finished_at = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job::submit(
            Uuid::nil(),
            Uuid::nil(),
            JobKind::Transform,
            "alice",
            Value::Null,
            2,
            Utc::now(),
        )
        .unwrap()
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
