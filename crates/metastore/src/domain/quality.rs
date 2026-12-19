//! Quality monitors as the control plane keeps them (business-spec
//! quality_monitors, migration 0044): the definition (lake-catalog's
//! domain::monitor), who and where refreshes run, the metric tables, and
//! each refresh's jobs and state. M1 only.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Job, JobStatus};
use lake_catalog::domain::monitor::MonitorDefinition;
use lake_kernel::domain::DomainError;

/// A monitor row.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredMonitor {
    /// The monitored table (one monitor per table).
    pub table_id: Uuid,
    /// The workspace whose data plane runs the refresh jobs.
    pub workspace_id: Uuid,
    /// The creator: refresh jobs run as this principal, who owns the
    /// metric tables.
    pub owner: String,
    pub definition: MonitorDefinition,
    pub output_schema_id: Uuid,
    /// None once the metric table was dropped.
    pub profile_table_id: Option<Uuid>,
    pub drift_table_id: Option<Uuid>,
    /// The next cron slot; None without a schedule or while paused.
    pub next_refresh_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    pub updated_at: Option<DateTime<Utc>>,
    pub updated_by: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshState {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl RefreshState {
    pub fn as_str(self) -> &'static str {
        match self {
            RefreshState::Pending => "pending",
            RefreshState::Running => "running",
            RefreshState::Succeeded => "succeeded",
            RefreshState::Failed => "failed",
            RefreshState::Cancelled => "cancelled",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        [
            RefreshState::Pending,
            RefreshState::Running,
            RefreshState::Succeeded,
            RefreshState::Failed,
            RefreshState::Cancelled,
        ]
        .into_iter()
        .find(|s| s.as_str() == raw)
        .ok_or_else(|| DomainError::Invalid(format!("unknown refresh state {raw:?}")))
    }

    pub fn is_active(self) -> bool {
        matches!(self, RefreshState::Pending | RefreshState::Running)
    }

    /// The state of a refresh whose jobs are in `statuses` (a missing job
    /// counts as failed): failed or cancelled as soon as one is, succeeded
    /// when all are, running once one runs or finished, else pending.
    pub fn of_jobs(statuses: &[Option<JobStatus>]) -> Self {
        let status = |s: &Option<JobStatus>| s.unwrap_or(JobStatus::Failed);
        if statuses.iter().any(|s| status(s) == JobStatus::Failed) {
            RefreshState::Failed
        } else if statuses.iter().any(|s| status(s) == JobStatus::Cancelled) {
            RefreshState::Cancelled
        } else if statuses.iter().all(|s| status(s) == JobStatus::Succeeded) {
            RefreshState::Succeeded
        } else if statuses.iter().any(|s| status(s) != JobStatus::Pending) {
            RefreshState::Running
        } else {
            RefreshState::Pending
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshTrigger {
    Manual,
    Schedule,
}

impl RefreshTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            RefreshTrigger::Manual => "manual",
            RefreshTrigger::Schedule => "schedule",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "manual" => Ok(RefreshTrigger::Manual),
            "schedule" => Ok(RefreshTrigger::Schedule),
            other => Err(DomainError::Invalid(format!(
                "unknown refresh trigger {other:?}"
            ))),
        }
    }
}

/// Longest error a refresh keeps (a job's error, cut).
pub const MAX_REFRESH_ERROR: usize = 4096;

/// One refresh: its jobs and the state settled from them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorRefresh {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub table_id: Uuid,
    pub trigger: RefreshTrigger,
    pub state: RefreshState,
    pub profile_job: Uuid,
    /// None when the definition has nothing to compare.
    pub drift_job: Option<Uuid>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    pub finished_at: Option<DateTime<Utc>>,
}

impl MonitorRefresh {
    pub fn job_ids(&self) -> Vec<Uuid> {
        std::iter::once(self.profile_job)
            .chain(self.drift_job)
            .collect()
    }

    /// Settle the state from the jobs (`None`: a job not found). Returns
    /// whether anything changed.
    pub fn settle(&mut self, jobs: &[Option<Job>], now: DateTime<Utc>) -> bool {
        if !self.state.is_active() {
            return false;
        }
        let statuses: Vec<Option<JobStatus>> =
            jobs.iter().map(|j| j.as_ref().map(|j| j.status)).collect();
        let state = RefreshState::of_jobs(&statuses);
        if state == self.state {
            return false;
        }
        self.state = state;
        if !state.is_active() {
            self.finished_at = Some(now);
            self.error = jobs
                .iter()
                .flatten()
                .find_map(|j| j.error.clone())
                .map(|e| e.chars().take(MAX_REFRESH_ERROR).collect());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers("AC-AI17-24")
    #[test]
    fn a_refresh_follows_its_jobs() {
        use JobStatus::*;
        let of = |s: &[JobStatus]| {
            RefreshState::of_jobs(&s.iter().copied().map(Some).collect::<Vec<_>>())
        };
        assert_eq!(of(&[Pending, Pending]), RefreshState::Pending);
        assert_eq!(of(&[Running, Pending]), RefreshState::Running);
        assert_eq!(of(&[Succeeded, Pending]), RefreshState::Running);
        assert_eq!(of(&[Succeeded, Succeeded]), RefreshState::Succeeded);
        assert_eq!(of(&[Succeeded, Failed]), RefreshState::Failed);
        assert_eq!(of(&[Cancelled, Running]), RefreshState::Cancelled);
        assert_eq!(
            RefreshState::of_jobs(&[Some(Succeeded), None]),
            RefreshState::Failed
        );
    }
}
