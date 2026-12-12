//! Daily use of a database instance (business-spec oltp, phase 8): stopping
//! and starting it, its capacity, and backups. The data plane does the work
//! as jobs; the control plane records the instance's state, its settings and
//! each backup's job, kind and expiry - never a dump, a connection or a key.
//!
//! The jobs keep the `oltp_provision` job kind (no new kind in the jobs
//! table); their payload names an `action`, and the agent sees them as
//! `oltp_state` and `oltp_backup` (agent.proto JobSpec.kind).

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::JobStatus;
use super::oltp::InstanceState;
use lake_kernel::domain::DomainError;

pub const CAPACITIES: [&str; 4] = ["CU_1", "CU_2", "CU_4", "CU_8"];
pub const DEFAULT_CAPACITY: &str = "CU_1";
pub const DEFAULT_RETENTION_DAYS: i32 = 7;
pub const MAX_RETENTION_DAYS: i32 = 35;
/// Hours between scheduled backups of one instance.
pub const BACKUP_EVERY_HOURS: i64 = 24;

pub fn check_capacity(raw: &str) -> Result<(), DomainError> {
    if CAPACITIES.contains(&raw) {
        return Ok(());
    }
    Err(DomainError::Invalid(format!(
        "capacity must be one of {}",
        CAPACITIES.join(", ")
    )))
}

pub fn check_retention(days: i32) -> Result<(), DomainError> {
    if (1..=MAX_RETENTION_DAYS).contains(&days) {
        return Ok(());
    }
    Err(DomainError::Invalid(format!(
        "backup_retention_days must be between 1 and {MAX_RETENTION_DAYS}"
    )))
}

/// What a daily-use job of an instance does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OltpAction {
    Stop,
    Start,
    Backup,
    /// Delete an expired backup's dump from backup storage.
    DeleteBackup,
}

impl OltpAction {
    /// The payload's `action`.
    pub fn as_str(self) -> &'static str {
        match self {
            OltpAction::Stop => "stop",
            OltpAction::Start => "start",
            OltpAction::Backup => "backup",
            OltpAction::DeleteBackup => "delete_backup",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [
            OltpAction::Stop,
            OltpAction::Start,
            OltpAction::Backup,
            OltpAction::DeleteBackup,
        ]
        .into_iter()
        .find(|a| a.as_str() == raw)
    }

    /// agent.proto JobSpec.kind of the job.
    pub fn wire_kind(self) -> &'static str {
        match self {
            OltpAction::Stop | OltpAction::Start => "oltp_state",
            OltpAction::Backup | OltpAction::DeleteBackup => "oltp_backup",
        }
    }
}

/// The requested state of setDatabaseInstanceState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Running,
    Stopped,
}

impl Target {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "running" => Ok(Target::Running),
            "stopped" => Ok(Target::Stopped),
            _ => Err(DomainError::Invalid(
                "state must be running or stopped".into(),
            )),
        }
    }
}

/// What a state change does from `current`: the job to queue and the state
/// to record now, or nothing when it is already there or on its way.
pub fn transition(
    current: InstanceState,
    target: Target,
) -> Result<Option<(OltpAction, InstanceState)>, DomainError> {
    use InstanceState::*;
    match (current, target) {
        (Available | Starting, Target::Running) | (Stopped | Stopping, Target::Stopped) => Ok(None),
        (Available, Target::Stopped) => Ok(Some((OltpAction::Stop, Stopping))),
        (Stopped, Target::Running) => Ok(Some((OltpAction::Start, Starting))),
        (Provisioning, _) | (Stopping, Target::Running) | (Starting, Target::Stopped) => {
            Err(DomainError::Invalid(format!(
                "FAILED_PRECONDITION: the instance is {}; try again once it settles",
                current.as_str()
            )))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupKind {
    Scheduled,
    Manual,
}

impl BackupKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BackupKind::Scheduled => "scheduled",
            BackupKind::Manual => "manual",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "scheduled" => Ok(BackupKind::Scheduled),
            "manual" => Ok(BackupKind::Manual),
            _ => Err(DomainError::Invalid(format!("unknown backup kind {raw:?}"))),
        }
    }
}

/// One backup: the job that takes it (its id is the backup id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseBackup {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub instance_id: Uuid,
    pub kind: BackupKind,
    pub created_at: DateTime<Utc>,
    /// Scheduled backups expire after the instance's retention; manual
    /// ones are kept until the instance goes.
    pub expires_at: Option<DateTime<Utc>>,
    /// Status of its job, and the dump's size once it succeeded.
    pub job_status: JobStatus,
    pub size_bytes: Option<i64>,
}

impl DatabaseBackup {
    /// openapi DatabaseBackup.state.
    pub fn state(&self) -> &'static str {
        match self.job_status {
            JobStatus::Succeeded => "succeeded",
            JobStatus::Failed | JobStatus::Cancelled => "failed",
            _ => "running",
        }
    }
}

/// When a backup taken at `at` by `kind` expires.
pub fn expiry(kind: BackupKind, at: DateTime<Utc>, retention_days: i32) -> Option<DateTime<Utc>> {
    match kind {
        BackupKind::Scheduled => Some(at + Duration::days(i64::from(retention_days))),
        BackupKind::Manual => None,
    }
}

/// What to do with an expired backup on a scheduler pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpiredStep {
    /// Its dump is gone: drop the record.
    Forget,
    /// Queue the job that deletes its dump.
    Delete,
    /// Its backup or deletion job is still open: try on a later pass.
    Wait,
}

/// The step for an expired backup, from the status of the job that took it
/// and of its deletion job (if one was queued). A failed deletion is tried
/// again; deleting a dump that is not there succeeds, so a backup whose job
/// failed is deleted like any other.
pub fn expired_step(backup: JobStatus, deletion: Option<JobStatus>) -> ExpiredStep {
    let open = |s: JobStatus| matches!(s, JobStatus::Pending | JobStatus::Running);
    match deletion {
        Some(JobStatus::Succeeded) => ExpiredStep::Forget,
        Some(s) if open(s) => ExpiredStep::Wait,
        _ if open(backup) => ExpiredStep::Wait,
        _ => ExpiredStep::Delete,
    }
}

/// The object key of a backup in the data plane's storage, under the
/// workspace's prefix: `oltp-backups/<workspace>/<database>/<backup>.sql`.
pub fn backup_key(workspace: Uuid, database: &str, backup: Uuid) -> String {
    format!("oltp-backups/{workspace}/{database}/{backup}.sql")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_changes_queue_one_job_or_none() {
        use InstanceState::*;
        assert_eq!(
            transition(Available, Target::Stopped).unwrap(),
            Some((OltpAction::Stop, Stopping))
        );
        assert_eq!(
            transition(Stopped, Target::Running).unwrap(),
            Some((OltpAction::Start, Starting))
        );
        assert_eq!(transition(Stopped, Target::Stopped).unwrap(), None);
        assert_eq!(transition(Starting, Target::Running).unwrap(), None);
        assert!(transition(Provisioning, Target::Stopped).is_err());
        assert!(transition(Stopping, Target::Running).is_err());
    }

    #[test]
    fn settings_and_wire_kinds() {
        assert!(check_capacity("CU_4").is_ok());
        assert!(check_capacity("CU_3").is_err());
        assert!(
            check_retention(35).is_ok()
                && check_retention(0).is_err()
                && check_retention(36).is_err()
        );
        assert_eq!(OltpAction::Backup.wire_kind(), "oltp_backup");
        assert_eq!(OltpAction::parse("stop"), Some(OltpAction::Stop));
        let at = Utc::now();
        assert_eq!(
            expiry(BackupKind::Scheduled, at, 7),
            Some(at + Duration::days(7))
        );
        assert_eq!(expiry(BackupKind::Manual, at, 7), None);
        assert_eq!(OltpAction::DeleteBackup.wire_kind(), "oltp_backup");
        assert_eq!(
            OltpAction::parse("delete_backup"),
            Some(OltpAction::DeleteBackup)
        );
        let ws = Uuid::nil();
        assert_eq!(
            backup_key(ws, "db_1", ws),
            format!("oltp-backups/{ws}/db_1/{ws}.sql")
        );
    }

    #[test]
    fn expired_backups_are_deleted_once_their_jobs_settle() {
        use JobStatus::*;
        assert_eq!(expired_step(Succeeded, None), ExpiredStep::Delete);
        assert_eq!(expired_step(Failed, None), ExpiredStep::Delete);
        assert_eq!(expired_step(Running, None), ExpiredStep::Wait);
        assert_eq!(expired_step(Succeeded, Some(Pending)), ExpiredStep::Wait);
        assert_eq!(expired_step(Succeeded, Some(Failed)), ExpiredStep::Delete);
        assert_eq!(
            expired_step(Succeeded, Some(Succeeded)),
            ExpiredStep::Forget
        );
    }
}
