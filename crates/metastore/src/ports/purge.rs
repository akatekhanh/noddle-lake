//! Ports of the account purge (ADR-039, business-spec
//! platform_operations.lifecycle). Records are read and deleted as
//! lake_purger, scoped to the account by row-level security; the purge's
//! own progress lives in the platform plane; data-plane resources are
//! reached through the channels the platform already has (the deleted-secrets
//! tombstones, oltp_provision jobs, the managed bucket) and through
//! workspace_purge jobs (agent.proto WorkspacePurge).

use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::platform_ops::purge::PurgeRun;
use crate::domain::platform_ops::purge_plan::{ForeignKey, PurgePlan, TenantTable};
use lake_kernel::application::AppResult;

/// The account row as the purge reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgeAccount {
    pub id: Uuid,
    pub name: String,
    /// saas, hybrid or byoc.
    pub mode: String,
    pub status: String,
    pub fga_store: Option<String>,
}

/// A database instance whose Postgres database the purge drops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgeInstance {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub database: String,
}

/// What the account holds outside its rows, read before anything goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holdings {
    pub workspaces: Vec<Uuid>,
    pub instances: Vec<PurgeInstance>,
    /// Managed storage it may hold: catalog roots, managed table, volume and
    /// model locations, recorded orphans (domain purge::managed_prefixes
    /// decides what is deleted).
    pub storage: Vec<String>,
    /// Its external locations, external tables and volumes: never touched.
    pub external: Vec<String>,
}

/// The tenant records of one account, as lake_purger.
#[async_trait]
pub trait TenantRecords: Send + Sync {
    /// The tenant tables of schema public and the foreign keys into them,
    /// read from the catalog (the plan is generated from them).
    async fn schema(&self) -> AppResult<(Vec<TenantTable>, Vec<ForeignKey>)>;
    async fn account(&self, id: Uuid) -> AppResult<Option<PurgeAccount>>;
    /// Accounts other than `except` (deleted ones aside) that use `store`.
    async fn store_users(&self, store: &str, except: Uuid) -> AppResult<i64>;
    async fn holdings(&self, account: Uuid) -> AppResult<Holdings>;
    /// Every id an authorization tuple of the account can carry: the `id`
    /// of each of its rows (and service principals' application ids).
    async fn object_ids(&self, account: Uuid) -> AppResult<BTreeSet<Uuid>>;
    /// The account's rows in each of `tables`.
    async fn counts(&self, account: Uuid, tables: &[String]) -> AppResult<BTreeMap<String, i64>>;
    /// Read-only (status closing), credentials deleted (purge_plan
    /// CREDENTIALS), pending jobs cancelled.
    async fn freeze(&self, account: Uuid) -> AppResult<()>;
    /// Record the deleted-secrets tombstone `account-<id>` (the data planes
    /// destroy the account's data key on it); returns its seq. Idempotent.
    async fn shred_tombstone(&self, account: Uuid) -> AppResult<i64>;
    /// The status of each of `jobs` still recorded.
    async fn job_states(&self, account: Uuid, jobs: &[Uuid]) -> AppResult<Vec<(Uuid, String)>>;
    /// Detach, then delete in the plan's order, in batches; rows deleted
    /// per table.
    async fn delete(&self, account: Uuid, plan: &PurgePlan) -> AppResult<BTreeMap<String, u64>>;
    /// The tombstone: status deleted, id, name, mode and dates kept,
    /// everything else that names a person or a credential cleared.
    async fn tombstone(&self, account: Uuid) -> AppResult<()>;
}

/// The purge runs, in the platform plane.
#[async_trait]
pub trait PurgeJournal: Send + Sync {
    async fn run(&self, account: Uuid) -> AppResult<Option<PurgeRun>>;
    /// Insert or replace the run.
    async fn save(&self, run: &PurgeRun) -> AppResult<()>;
    /// Take (or renew) the run's lease until `until`; false while another
    /// holder has it, so two processes never purge one account at once.
    async fn claim(&self, account: Uuid, holder: Uuid, until: DateTime<Utc>) -> AppResult<bool>;
    async fn release(&self, account: Uuid, holder: Uuid) -> AppResult<()>;
}

/// The account's authorization data.
#[async_trait]
pub trait AuthzPurge: Send + Sync {
    /// The deployment's bootstrap store, never deleted.
    async fn bootstrap_store(&self) -> AppResult<Option<String>>;
    /// Delete the tuples of a shared store whose object or user names one
    /// of `ids`; returns how many.
    async fn delete_tuples_of(&self, store: &str, ids: &BTreeSet<Uuid>) -> AppResult<u64>;
    /// Delete every tuple of the account's own store, then the store;
    /// returns how many tuples. Repeating it is harmless.
    async fn delete_store(&self, store: &str) -> AppResult<u64>;
}

/// Managed storage this process reaches with its own identity (saas).
#[async_trait]
pub trait StoragePurge: Send + Sync {
    /// Delete every object under `prefix` (`s3://bucket/key/`); returns how
    /// many. An empty prefix is fine.
    async fn delete_prefix(&self, prefix: &str) -> AppResult<u64>;
}

/// One workspace's data-plane resources only its agent can remove.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspacePurge {
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    /// Managed prefixes the agent deletes (hybrid: the customer's bucket).
    pub storage_prefixes: Vec<String>,
    /// Drop the serving database ws_<id>, its reader and staging tables.
    pub serving: bool,
}

/// What a data plane did with a workspace purge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaneReach {
    Done,
    /// Asked; not finished yet.
    Pending,
    /// No channel reaches it; the reason is reported as left behind.
    Unavailable(String),
}

/// The workspace purge seam (agent.proto WorkspacePurge, kind
/// workspace_purge): asked again on every pass until Done or Unavailable,
/// so an implementation must find what it already asked for.
#[async_trait]
pub trait DataPlanePurge: Send + Sync {
    async fn purge_workspace(&self, request: &WorkspacePurge) -> AppResult<PlaneReach>;
}

/// Queue the drop of an instance's database and logins (an oltp_provision
/// drop job, like deleteDatabaseInstance's); returns the job id.
#[async_trait]
pub trait OltpDrops: Send + Sync {
    async fn queue_drop(&self, account: Uuid, instance: &PurgeInstance) -> AppResult<Uuid>;
}
