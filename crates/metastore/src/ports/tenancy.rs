//! Ports of the tenancy context (business-spec tenancy, ADR-024): the
//! account registry, the data-plane registry, per-account authorization
//! stores and, for a byoc deployment, the platform it pulls from.
//!
//! The registry spans tenants by nature (the platform lists every account,
//! an agent connects before any tenant is known), so these ports are not
//! part of the tenant-scoped unit of work; every method names the account
//! it reads or writes.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{Account, AccountStatus, Admission, DataPlane};
use lake_kernel::application::AppResult;

/// A page of accounts with their workspace counts.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountRow {
    pub account: Account,
    /// Live count (saas, hybrid) or the last reported one (byoc).
    pub workspace_count: i64,
}

/// What a byoc deployment reports (DeploymentReport; no customer names).
#[derive(Clone, Debug, PartialEq)]
pub struct HealthReport {
    pub version: String,
    pub healthy: bool,
    pub workspace_count: Option<i64>,
    pub connected_agents: Option<i64>,
    /// Billing meters by name.
    pub usage: Option<Value>,
}

/// The account registry (the `accounts` table).
#[async_trait]
pub trait AccountStore: Send + Sync {
    /// One account by id.
    async fn get(&self, id: Uuid) -> AppResult<Option<Account>>;
    /// One account by its platform-unique name.
    async fn by_name(&self, name: &str) -> AppResult<Option<Account>>;
    /// Accounts by name strictly after `after`, optionally of one status.
    async fn list(
        &self,
        status: Option<AccountStatus>,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<AccountRow>>;
    /// Workspaces of `account` now, and those created after `since`.
    async fn usage(&self, account: Uuid, since: DateTime<Utc>) -> AppResult<(i64, i64)>;
    /// A new account; ALREADY_EXISTS when its name or id is taken.
    /// `token_hash` is a byoc deployment token's SHA-256 (hex).
    async fn insert(&self, account: &Account, token_hash: Option<&str>) -> AppResult<()>;
    /// Insert the account unless its id exists; either way return the row.
    /// A row with the same id and another name is INVALID_PARAMETER_VALUE.
    async fn ensure(&self, account: &Account) -> AppResult<Account>;
    /// Save status, quotas, products, engines, display name, mode, store
    /// and default workspace.
    async fn update(&self, account: &Account) -> AppResult<()>;
    /// The stored deployment token hash of a byoc account.
    async fn token_hash(&self, account: Uuid) -> AppResult<Option<String>>;
    /// Record a byoc deployment's pull (report None) or health report.
    async fn record_deployment(
        &self,
        account: Uuid,
        at: DateTime<Utc>,
        report: Option<&HealthReport>,
    ) -> AppResult<()>;
}

/// The data-plane registry (business-spec tenancy.data_planes, R-11).
#[async_trait]
pub trait DataPlaneStore: Send + Sync {
    /// The planes `account` owns, by name, with their agents.
    async fn of_account(&self, account: Uuid) -> AppResult<Vec<DataPlane>>;
    /// One plane by id, with its agents (any account, or managed).
    async fn get(&self, id: Uuid) -> AppResult<Option<DataPlane>>;
    /// A new plane with its first agent; ALREADY_EXISTS when the name is
    /// taken in the account or the identity on the platform.
    async fn register(&self, plane: &DataPlane, by: &str) -> AppResult<()>;
    /// Add identities to a plane (ALREADY_EXISTS when one is registered
    /// anywhere, revoked included) and revoke others of the same plane.
    async fn change_agents(
        &self,
        plane: &DataPlane,
        add: &[String],
        revoke: &[String],
        (by, at): (&str, DateTime<Utc>),
    ) -> AppResult<()>;
    /// Make sure a plane exists with these agents (startup seeding of the
    /// managed plane and of a hybrid bootstrap plane). Identities registered
    /// to another plane are skipped and returned.
    async fn seed(&self, plane: &DataPlane, by: &str) -> AppResult<Vec<String>>;
    /// Where the agent with this identity works; None when it is not
    /// registered or was revoked.
    async fn admission(&self, identity: &str) -> AppResult<Option<Admission>>;
    /// Assign the account's workspaces without a plane to `plane`.
    async fn assign_unplaced(&self, account: Uuid, plane: Uuid) -> AppResult<u64>;
    /// Live agent identities of the plane `workspace` runs on, or of every
    /// plane of its account while it has none.
    async fn agents_for_workspace(&self, account: Uuid, workspace: Uuid) -> AppResult<Vec<String>>;
}

/// Authorization stores (ADR-005, ADR-024): every account has its own.
#[async_trait]
pub trait AuthzStores: Send + Sync {
    /// Create a new store (with the current model) for a new account;
    /// returns its id.
    async fn create_store(&self, account_name: &str) -> AppResult<String>;
}

/// A byoc deployment's view of the platform plane (pull and push only; the
/// platform never calls a deployment).
#[async_trait]
pub trait PlatformLink: Send + Sync {
    /// getDeploymentRecord: the account record, or UNAUTHENTICATED.
    async fn record(&self) -> AppResult<Account>;
    /// reportDeploymentHealth.
    async fn report(&self, report: &HealthReport) -> AppResult<()>;
}
