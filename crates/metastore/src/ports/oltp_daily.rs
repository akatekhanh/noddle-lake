//! Ports of daily database-instance use (phase 8, migration 0012): the
//! instance's state and settings and its backups in the calling workspace
//! (part of the unit of work), and the scheduler's cross-tenant view of
//! instances due a backup.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::oltp_daily::DatabaseBackup;
use crate::domain::{InstanceState, JobStatus};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

#[async_trait]
pub trait OltpDailyRepository: Send {
    /// Persist state, last_job_id, capacity and backup_retention_days.
    async fn save_instance(&mut self, instance: &crate::domain::DatabaseInstance) -> AppResult<()>;
    /// Move the instance to `to` only from `from`; true when it moved.
    async fn set_state(
        &mut self,
        instance: Uuid,
        from: InstanceState,
        to: InstanceState,
    ) -> AppResult<bool>;
    /// Record a backup (its job is inserted in the same unit of work).
    async fn insert_backup(&mut self, backup: &DatabaseBackup) -> AppResult<()>;
    /// The instance's backups, newest first, with their jobs' status and
    /// size; expired ones are left out.
    async fn list_backups(
        &mut self,
        instance: Uuid,
        now: DateTime<Utc>,
        limit: usize,
    ) -> AppResult<Vec<DatabaseBackup>>;
    /// The backup whose job is `job`, if any.
    async fn backup_of_job(&mut self, job: Uuid) -> AppResult<Option<DatabaseBackup>>;
    /// Record the job that deletes an expired backup's dump.
    async fn set_backup_deletion(&mut self, backup: Uuid, job: Uuid) -> AppResult<()>;
    /// Drop a backup's record (its dump is gone).
    async fn forget_backup(&mut self, backup: Uuid) -> AppResult<()>;
}

/// An instance due its scheduled backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueBackup {
    pub tenant: Tenant,
    pub instance_id: Uuid,
}

/// A backup past its expiry, with its jobs' statuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpiredBackup {
    pub tenant: Tenant,
    pub backup_id: Uuid,
    pub instance_id: Uuid,
    /// Status of the job that took it.
    pub backup_status: JobStatus,
    /// Status of its deletion job, once one was queued.
    pub deletion_status: Option<JobStatus>,
}

/// Every tenant's database instances, as the scheduler sees them.
#[async_trait]
pub trait OltpFleet: Send + Sync {
    /// AVAILABLE instances whose newest scheduled backup started before
    /// `before` (or that have none), at most `limit`.
    async fn due_backups(&self, before: DateTime<Utc>, limit: usize) -> AppResult<Vec<DueBackup>>;
    /// Backups that expired before `now`, oldest first, at most `limit`.
    async fn expired_backups(
        &self,
        now: DateTime<Utc>,
        limit: usize,
    ) -> AppResult<Vec<ExpiredBackup>>;
}
