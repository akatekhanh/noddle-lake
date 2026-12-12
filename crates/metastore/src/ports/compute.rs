//! Ports of the compute context (business-spec compute): the computes of
//! the calling workspace inside the unit of work, and the fleet - every
//! tenant's computes as the scheduler sees them (auto-start and auto-stop,
//! claim admission, attached-engine credentials), which spans tenants like
//! the job queue does.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::compute::lifecycle::{FleetEntry, Transition};
use crate::domain::compute::{
    Compute, ComputeKind, ComputeLevel, ComputeState, Engine, HealthSample, StateEvent,
};
use lake_kernel::application::AppResult;
use lake_kernel::ports::StoredSubject;

/// Live job counts of one compute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JobCounts {
    pub running: i64,
    /// Pending jobs with attempts left.
    pub queued: i64,
}

/// Computes of the calling workspace (part of the unit of work).
#[async_trait]
pub trait ComputeRepository: Send {
    /// Fails with AlreadyExists on a duplicate name in the workspace.
    async fn insert(&mut self, c: &Compute) -> AppResult<()>;
    /// Insert the workspace's default compute unless it has one; true when inserted.
    async fn insert_default(&mut self, c: &Compute) -> AppResult<bool>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Compute>>;
    /// The calling workspace's default compute, if created.
    async fn default_compute(&mut self) -> AppResult<Option<Compute>>;
    /// Computes ordered by name, optionally of one engine or kind.
    async fn list(
        &mut self,
        engine: Option<Engine>,
        kind: Option<ComputeKind>,
    ) -> AppResult<Vec<Compute>>;
    /// Persist name, size, max_workers and auto_stop_minutes.
    async fn update(&mut self, c: &Compute) -> AppResult<()>;
    async fn delete(&mut self, id: Uuid) -> AppResult<bool>;
    /// Move to `to` when the state is one of `from`, recording a timeline
    /// event; true when the state changed.
    async fn set_state(
        &mut self,
        id: Uuid,
        from: &[ComputeState],
        to: ComputeState,
        message: &str,
    ) -> AppResult<bool>;
    /// Store the hash of an attached compute's new secret.
    async fn set_secret(&mut self, id: Uuid, secret_hash: &str) -> AppResult<()>;
    /// Running and queued jobs of each compute, in input order.
    async fn job_counts(&mut self, ids: &[Uuid]) -> AppResult<Vec<JobCounts>>;
    /// Put a job on a compute.
    async fn assign_job(&mut self, job: Uuid, compute: Uuid) -> AppResult<()>;
    /// Jobs of the compute that failed at or after `since`.
    async fn failures(&mut self, compute: Uuid, since: DateTime<Utc>) -> AppResult<i64>;
    /// State changes at or after `since`, oldest first.
    async fn timeline(&mut self, compute: Uuid, since: DateTime<Utc>)
    -> AppResult<Vec<StateEvent>>;
    /// Health samples at or after `since`, oldest first.
    async fn samples(
        &mut self,
        compute: Uuid,
        since: DateTime<Utc>,
    ) -> AppResult<Vec<HealthSample>>;

    /// The compute's granted ACL rows (CAN_USE, CAN_MONITOR, CAN_MANAGE).
    async fn acl(&mut self, compute: Uuid) -> AppResult<Vec<(String, ComputeLevel)>>;
    /// True when the row was new; `subject` is its tuple's subject.
    async fn acl_add(
        &mut self,
        compute: Uuid,
        principal: &str,
        level: ComputeLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn acl_remove(
        &mut self,
        compute: Uuid,
        principal: &str,
        level: ComputeLevel,
    ) -> AppResult<Option<StoredSubject>>;
}

/// What an attached engine's bearer token resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeCredential {
    pub compute_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub principal: String,
    pub engine: Engine,
    /// None until the first rotateComputeSecret.
    pub secret_hash: Option<String>,
}

/// One job's compute, for its offer (agent.proto JobOffer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobPlacement {
    pub job_id: Uuid,
    pub compute_id: Uuid,
    pub engine: Engine,
}

/// Every tenant's computes, as the scheduler sees them (lake_scheduler).
#[async_trait]
pub trait ComputeFleet: Send + Sync {
    /// Workers the account's managed computes that are on (starting,
    /// running or stopping) may run at once in total, leaving `except` and
    /// the workspaces' default computes out.
    async fn configured_workers(&self, account: Uuid, except: Option<Uuid>) -> AppResult<i64>;
    /// Computes that are not stopped, with their job counts.
    async fn active(&self) -> AppResult<Vec<FleetEntry>>;
    /// Apply a transition unless the state changed meanwhile; true when applied.
    async fn transition(&self, entry: &FleetEntry, t: &Transition) -> AppResult<bool>;
    /// Record one health sample per entry.
    async fn sample(&self, entries: &[FleetEntry], at: DateTime<Utc>) -> AppResult<()>;
    /// The attached compute a client id belongs to.
    async fn credential(&self, client_id: Uuid) -> AppResult<Option<ComputeCredential>>;
    /// An attached compute's principal called: it is running.
    async fn seen(&self, compute: Uuid, at: DateTime<Utc>) -> AppResult<()>;
    /// The compute of each job that has one.
    async fn placements(&self, jobs: &[Uuid]) -> AppResult<Vec<JobPlacement>>;
}
