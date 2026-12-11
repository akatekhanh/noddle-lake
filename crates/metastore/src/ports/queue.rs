//! The job queue as the scheduler sees it (business-spec state_machine). Jobs
//! are rows of the metastore database; unlike a unit of work, the queue spans
//! every tenant, because a data-plane agent serves jobs of any workspace it
//! is connected for. Only the scheduler (agent stream server, lease sweeper)
//! uses it.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::application::AppResult;
use crate::domain::{Job, JobKind, JobStatus};

/// A serve_copy job that finished: its mart now serves this snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServedSnapshot {
    pub mart_id: Uuid,
    pub snapshot_id: i64,
}

/// What a succeeded job changes besides its own row, saved in the same
/// transaction as the job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion {
    /// A serve_copy job: its mart now serves this snapshot.
    Served(ServedSnapshot),
    /// A sync_table job: the Postgres table now holds this snapshot.
    Synced {
        synced_table_id: Uuid,
        snapshot_id: i64,
    },
    /// An oltp_provision job created its instance's database.
    Provisioned { instance_id: Uuid },
    /// A change_feed run applied source transactions up to this LSN.
    FeedApplied { change_feed_id: Uuid, lsn: String },
}

/// How `lock` treats a row another transaction holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockWait {
    /// FOR UPDATE SKIP LOCKED: competing claims and sweeps lose at once.
    Skip,
    /// FOR UPDATE: an agent's own result waits for a concurrent heartbeat.
    Wait,
}

#[async_trait]
pub trait JobQueue: Send + Sync {
    /// Pending jobs of these kinds with attempts left, oldest first.
    async fn pending(&self, kinds: &[JobKind], limit: usize) -> AppResult<Vec<(Uuid, JobKind)>>;
    /// Lock one job row. None when it does not exist or, with `LockWait::Skip`,
    /// another transaction holds it - a competing claim loses (AC-JOB-01).
    async fn lock(&self, id: Uuid, wait: LockWait) -> AppResult<Option<(Job, Box<dyn JobLock>)>>;
    /// Extend the leases of the jobs `agent` holds; returns the renewed ids.
    async fn renew(&self, agent: &str, ids: &[Uuid], until: DateTime<Utc>) -> AppResult<Vec<Uuid>>;
    /// Current status of each job that exists.
    async fn statuses(&self, ids: &[Uuid]) -> AppResult<Vec<(Uuid, JobStatus)>>;
    /// Running jobs whose lease ended before `now`.
    async fn expired(&self, now: DateTime<Utc>) -> AppResult<Vec<Uuid>>;
}

/// A locked job row. Dropping it releases the lock without changes.
#[async_trait]
pub trait JobLock: Send {
    /// Write the job's new state (and what its success changed) and release the lock.
    async fn save(self: Box<Self>, job: &Job, effect: Option<Completion>) -> AppResult<()>;
}
