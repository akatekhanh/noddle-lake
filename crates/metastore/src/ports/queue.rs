//! The job queue as the scheduler sees it (business-spec state_machine). Jobs
//! are rows of the metastore database; unlike a unit of work, the queue spans
//! every tenant, because a data-plane agent serves jobs of any workspace it
//! is connected for. Only the scheduler (agent stream server, lease sweeper)
//! uses it.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::compute::lifecycle::ComputeAdmission;
use crate::domain::job_ai::AiUsage;
use crate::domain::{Job, JobKind, JobStatus};
use lake_kernel::application::AppResult;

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
    /// An oltp_provision job created its instance's database, or started a
    /// stopped one: PROVISIONING or STARTING becomes AVAILABLE.
    Provisioned { instance_id: Uuid },
    /// A stop job (phase 8) refused and ended its database's connections:
    /// STOPPING becomes STOPPED.
    Stopped { instance_id: Uuid },
    /// A change_feed run applied source transactions up to this LSN.
    FeedApplied { change_feed_id: Uuid, lsn: String },
    /// A system_export job merged its batch: the table's export cursor (of
    /// the job's account) moves to `to_cursor`, never backwards.
    SystemExported {
        job_id: Uuid,
        table: &'static str,
        to_cursor: i64,
    },
    /// A vector_sync job rebuilt its index at this snapshot (phase 10).
    VectorSynced {
        index_id: Uuid,
        snapshot_id: i64,
        indexed_rows: i64,
    },
}

/// How `lock` treats a row another transaction holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockWait {
    /// FOR UPDATE SKIP LOCKED: competing claims and sweeps lose at once.
    Skip,
    /// FOR UPDATE: an agent's own result waits for a concurrent heartbeat.
    Wait,
}

/// Where a job runs (business-spec tenancy.data_planes): its account and
/// whether that account is active, and its workspace's data plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub account_id: Uuid,
    /// The account is trial or active.
    pub account_active: bool,
    /// The account is closing (its export window, or its purge running);
    /// its jobs are still claimed (openapi Account.status, ADR-039).
    pub account_closing: bool,
    pub data_plane_id: Option<Uuid>,
}

#[async_trait]
pub trait JobQueue: Send + Sync {
    /// Pending jobs of these kinds with attempts left, oldest first, of
    /// active accounts' workspaces on data plane `plane` only (R-11).
    async fn pending(
        &self,
        plane: Uuid,
        kinds: &[JobKind],
        limit: usize,
    ) -> AppResult<Vec<(Uuid, JobKind)>>;
    /// Where job `id` runs; None when it does not exist.
    async fn placement(&self, id: Uuid) -> AppResult<Option<Placement>>;
    /// Lock one job row. None when it does not exist or, with `LockWait::Skip`,
    /// another transaction holds it - a competing claim loses (AC-JOB-01).
    async fn lock(&self, id: Uuid, wait: LockWait) -> AppResult<Option<(Job, Box<dyn JobLock>)>>;
    /// Extend the leases of the jobs `agent` holds; returns the renewed ids.
    async fn renew(&self, agent: &str, ids: &[Uuid], until: DateTime<Utc>) -> AppResult<Vec<Uuid>>;
    /// Current status of each job that exists.
    async fn statuses(&self, ids: &[Uuid]) -> AppResult<Vec<(Uuid, JobStatus)>>;
    /// Running jobs whose lease ended before `now`.
    async fn expired(&self, now: DateTime<Utc>) -> AppResult<Vec<Uuid>>;
    /// Keep `usage` as the AI function counts of job `id` while `agent`
    /// holds it running at `attempt` (0: any attempt, an older agent);
    /// false when it no longer does (agent.proto JobProgress.ai).
    async fn record_ai_usage(
        &self,
        agent: &str,
        id: Uuid,
        attempt: u32,
        usage: AiUsage,
    ) -> AppResult<bool>;
}

/// A locked job row. Dropping it releases the lock without changes.
#[async_trait]
pub trait JobLock: Send {
    /// Write the job's new state (and what its success changed) and release the lock.
    async fn save(self: Box<Self>, job: &Job, effect: Option<Completion>) -> AppResult<()>;
    /// Lock the job's compute row too and read what admission needs (its
    /// state, size, max_workers and running jobs); None for a job on no
    /// compute (queued before phase 6).
    async fn compute(&mut self) -> AppResult<Option<ComputeAdmission>> {
        Ok(None)
    }
}
