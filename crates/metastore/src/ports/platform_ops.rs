//! Ports of the platform's own records (phase 11, business-spec
//! platform_operations): the usage ledger and the sources its rollup reads,
//! the staff records (platform audit, support access, closures, notices)
//! and the fleet records. Like the account registry these span accounts,
//! so every method names the account it reads or writes.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::PlaneAgent;
use crate::domain::platform_ops::fleet::{AgentStatus, FeatureFlag, FleetSettings, Release};
use crate::domain::platform_ops::lifecycle::Closure;
use crate::domain::platform_ops::notices::Notice;
use crate::domain::platform_ops::staff::StaffAction;
use crate::domain::platform_ops::support::SupportAccess;
use crate::domain::platform_ops::usage::{UsageFilter, UsageGroup, UsageRecord, UsageRow};
use lake_kernel::application::AppResult;

/// A compute's state timeline over a rollup window.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputeTimeline {
    pub compute_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub engine: String,
    pub kind: String,
    pub size: Option<String>,
    pub run_mode: String,
    pub placement: String,
    pub owner: String,
    /// Whether it was running when the window starts.
    pub running_at_from: bool,
    /// (at, running) in time order, inside the window.
    pub changes: Vec<(DateTime<Utc>, bool)>,
}

/// One finished stream_ingest run (its M1 result: bytes read).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamIngestRun {
    pub job_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub run_as: String,
    pub finished_at: DateTime<Utc>,
    pub bytes: i64,
    pub records: i64,
}

/// AI gateway usage of one endpoint and principal in one hour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiUsageHour {
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub endpoint_id: Uuid,
    pub endpoint: String,
    pub served_entity: Option<String>,
    pub principal: String,
    pub hour: DateTime<Utc>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub requests: i64,
}

/// An object metered by running time from its current state (database
/// instances, serving endpoints): no timeline is recorded for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningObject {
    pub id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub size: String,
    pub running: bool,
    pub created_at: DateTime<Utc>,
}

/// What the metastore knows of one catalog's managed storage now: the
/// bytes of its managed tables' current snapshots (Iceberg summary
/// total-files-size). Tables whose size is not recorded are counted apart
/// and add nothing; volumes and models have no recorded size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogStorage {
    pub catalog_id: Uuid,
    pub account_id: Uuid,
    pub name: String,
    pub storage_root: String,
    pub bytes: i64,
    /// Managed tables with a known size.
    pub tables: i64,
    /// Managed tables without one (no metadata or no size in its summary).
    pub unknown_tables: i64,
}

/// One finished mart refresh (a serve_copy job) - the serving meter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MartRefresh {
    pub job_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub run_as: String,
    pub mart_id: Option<String>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    /// Run time the agent reported (result.elapsed_ms), when it did.
    pub elapsed_ms: Option<i64>,
}

/// The usage ledger and its rollup's sources.
#[async_trait]
pub trait UsageLedger: Send + Sync {
    /// How far `source` has been rolled up (exclusive end of the last window).
    async fn rolled_until(&self, source: &str) -> AppResult<Option<DateTime<Utc>>>;
    async fn compute_timelines(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<ComputeTimeline>>;
    /// Succeeded stream_ingest jobs that finished in `[from, to)`.
    async fn stream_ingest_runs(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<StreamIngestRun>>;
    /// Serving-endpoint usage reported for requests in `[from, to)`, by hour.
    async fn ai_usage(&self, from: DateTime<Utc>, to: DateTime<Utc>)
    -> AppResult<Vec<AiUsageHour>>;
    async fn database_instances(&self) -> AppResult<Vec<RunningObject>>;
    async fn serving_endpoints(&self) -> AppResult<Vec<RunningObject>>;
    /// Catalogs of saas accounts with their managed tables' known size.
    async fn catalog_storage(&self) -> AppResult<Vec<CatalogStorage>>;
    /// serve_copy jobs (mart refreshes) that finished in `[from, to)`.
    async fn mart_refreshes(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<MartRefresh>>;
    /// Vector search endpoints (always running while they exist) and how
    /// many of their indexes are online or syncing.
    async fn vector_search_endpoints(&self) -> AppResult<Vec<(RunningObject, i64)>>;
    /// Insert the records - an id already in the ledger is ignored - and
    /// move `source`'s mark to `until`, in one transaction. Returns how
    /// many records were new.
    async fn commit(
        &self,
        source: &str,
        records: &[UsageRecord],
        until: DateTime<Utc>,
    ) -> AppResult<u64>;
    /// Usage summed by `groups` (always including the meter).
    async fn summary(
        &self,
        filter: &UsageFilter,
        groups: &[UsageGroup],
    ) -> AppResult<Vec<UsageRow>>;
}

/// A page of the platform audit log: entries newest first with their seq.
pub type StaffActions = Vec<(i64, StaffAction)>;

/// The platform audit log, support access, closures and notices.
#[async_trait]
pub trait StaffRecords: Send + Sync {
    async fn record_action(&self, action: &StaffAction) -> AppResult<()>;
    /// Newest first, before `before_seq`, optionally of one account or actor.
    async fn actions(
        &self,
        account: Option<Uuid>,
        actor: Option<&str>,
        before_seq: Option<i64>,
        limit: usize,
    ) -> AppResult<StaffActions>;
    async fn insert_support(&self, access: &SupportAccess) -> AppResult<()>;
    async fn save_support(&self, access: &SupportAccess) -> AppResult<()>;
    async fn support(&self, id: Uuid) -> AppResult<Option<SupportAccess>>;
    /// Newest first, optionally of one account.
    async fn support_list(
        &self,
        account: Option<Uuid>,
        limit: usize,
    ) -> AppResult<Vec<SupportAccess>>;
    async fn closure(&self, account: Uuid) -> AppResult<Option<Closure>>;
    /// Insert or replace the account's closure record.
    async fn save_closure(&self, closure: &Closure) -> AppResult<()>;
    /// Closures still requested or confirmed.
    async fn open_closures(&self) -> AppResult<Vec<Closure>>;
    async fn insert_notice(&self, notice: &Notice) -> AppResult<()>;
    /// Withdraw a notice; false when there is none (or it was withdrawn).
    async fn withdraw_notice(&self, id: Uuid, at: DateTime<Utc>) -> AppResult<bool>;
    /// Newest first; withdrawn and ended ones only when `all`.
    async fn notices(&self, all: bool, now: DateTime<Utc>) -> AppResult<Vec<Notice>>;
}

/// A data plane as the fleet lists it (managed or an account's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetPlane {
    pub id: Uuid,
    pub account_id: Option<Uuid>,
    pub name: String,
    pub kind: String,
    pub agents: Vec<PlaneAgent>,
}

/// Fleet records: planes, agent status, releases, rings, feature flags.
#[async_trait]
pub trait FleetRecords: Send + Sync {
    /// Every data plane with its agents, managed first, then by name.
    async fn planes(&self) -> AppResult<Vec<FleetPlane>>;
    async fn agent_statuses(&self) -> AppResult<Vec<AgentStatus>>;
    /// Upsert the status of the agents connected now.
    async fn save_agent_statuses(&self, statuses: &[AgentStatus]) -> AppResult<()>;
    /// Newest first.
    async fn releases(&self) -> AppResult<Vec<Release>>;
    async fn release(&self, id: Uuid) -> AppResult<Option<Release>>;
    /// ALREADY_EXISTS when the channel has that version.
    async fn insert_release(&self, release: &Release) -> AppResult<()>;
    async fn save_release(&self, release: &Release) -> AppResult<()>;
    /// Accounts with settings of their own (others use the defaults).
    async fn fleet_settings(&self) -> AppResult<Vec<FleetSettings>>;
    async fn save_fleet_settings(&self, settings: &FleetSettings) -> AppResult<()>;
    async fn flags(&self, account: Option<Uuid>) -> AppResult<Vec<FeatureFlag>>;
    async fn save_flag(&self, flag: &FeatureFlag) -> AppResult<()>;
}
