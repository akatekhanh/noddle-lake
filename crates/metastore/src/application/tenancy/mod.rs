//! Tenancy, the account side (business-spec tenancy, products,
//! compute.engines; ADR-024): which accounts this process serves, the
//! gates every request passes (status, products, engines), quotas, and the
//! account console's summary. Provisioning, data planes and byoc
//! deployments live in the submodules; the platform plane's operations in
//! `application::accounts`.

pub mod data_planes;
pub mod deployment;
pub mod provisioning;

use std::sync::Arc;

use chrono::Duration;
use uuid::Uuid;

use super::Core;
use crate::domain::data_plane::managed_plane_id;
use crate::domain::{Account, DeploymentMode, Engine, Product};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal, Tenant};

/// Quotas count workspace creations over this rolling window.
pub const CREATION_WINDOW_HOURS: i64 = 24;

/// Usage against the quotas (Account.usage).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub workspaces: i64,
    pub workspaces_created_last_24h: i64,
    /// Workers of the account's managed computes that are on, counted
    /// against max_running_workers (default computes excluded).
    pub running_workers: i64,
}

/// An account as the account console and the platform console show it.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountView {
    pub account: Account,
    /// Live (saas, hybrid) or last reported (byoc on the platform).
    pub workspace_count: i64,
    pub usage: Option<Usage>,
}

#[derive(Clone)]
pub struct TenancyService {
    core: Arc<Core>,
}

/// Whether this process serves `account`: a saas process serves saas and
/// hybrid accounts, a hybrid process hybrid ones, a byoc deployment its
/// own account only. A byoc account's record on the platform is served by
/// its deployment, never here.
pub(crate) fn serves(core: &Core, account: &Account) -> bool {
    let settings = &core.deps.settings;
    match settings.deployment_mode {
        DeploymentMode::Saas => account.mode != DeploymentMode::Byoc,
        DeploymentMode::Hybrid => account.mode == DeploymentMode::Hybrid,
        DeploymentMode::Byoc => account.id == settings.tenancy.bootstrap.account_id,
    }
}

/// The account `id`, NOT_FOUND when there is none.
pub(crate) async fn load(core: &Core, id: Uuid) -> AppResult<Account> {
    core.deps
        .tenancy
        .accounts
        .get(id)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Account, id))
}

/// PERMISSION_DENIED for every call of a suspended or deleted account
/// (AC-TEN-03, platform_operations.lifecycle).
pub fn require_active(account: &Account) -> AppResult<()> {
    if account.is_active() {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: account {} is {}.",
        account.name,
        account.status.as_str()
    )))
}

/// PERMISSION_DENIED for a write of a closing account: it is read-only for
/// its export window (platform_operations.lifecycle). `reads` are the
/// operations that only read although not sent as GET or HEAD.
pub fn require_writable(account: &Account, method: &str, operation: &str) -> AppResult<()> {
    const READS: [&str; 4] = [
        "generateTemporaryTableCredentials",
        "createDataToken",
        "getEffectivePermissions",
        "resolvePolicies",
    ];
    let read = matches!(method, "GET" | "HEAD") || READS.contains(&operation);
    if !account.is_read_only() || read {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: account {} is closing and read-only until its export window ends.",
        account.name
    )))
}

/// PERMISSION_DENIED when `product` is not enabled (product_rules).
pub fn require_product(account: &Account, product: Product) -> AppResult<()> {
    if account.has_product(product) {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: the {} product is not enabled for this account.",
        product.as_str()
    )))
}

/// Refuse one more workspace past a quota (AC-TEN-04).
pub(crate) async fn check_workspace_quota(
    core: &Core,
    account: &Account,
    uow: &mut dyn UnitOfWork,
) -> AppResult<()> {
    let since = core.now() - Duration::hours(CREATION_WINDOW_HOURS);
    let (total, recent) = uow.workspaces().usage(since).await?;
    match account.quotas.refuses_workspace(total, recent) {
        Some(msg) => Err(AppError::ResourceExhausted(msg)),
        None => Ok(()),
    }
}

/// The plane a new workspace runs on (tenancy.data_planes): the managed one
/// outside hybrid, where `requested` must be absent; in hybrid one of the
/// account's own planes, required.
pub(crate) async fn placement(
    core: &Core,
    account: &Account,
    requested: Option<&str>,
) -> AppResult<Uuid> {
    if account.mode.uses_managed_plane() {
        if requested.is_some() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: data_plane_id is only for hybrid accounts; this account's workspaces run on the managed data plane",
            ));
        }
        return Ok(managed_plane_id());
    }
    let raw = requested.ok_or_else(|| {
        AppError::invalid("INVALID_PARAMETER_VALUE: data_plane_id is required in a hybrid account")
    })?;
    let unknown = || {
        AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: data plane {raw} is not a data plane of this account"
        ))
    };
    let id = Uuid::parse_str(raw).map_err(|_| unknown())?;
    let plane = core
        .deps
        .tenancy
        .planes
        .get(id)
        .await?
        .ok_or_else(unknown)?;
    if plane.account_id != Some(account.id) {
        return Err(unknown());
    }
    Ok(plane.id)
}

impl TenancyService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        TenancyService { core }
    }

    /// The bootstrap account's tenant: tokens without an account part act
    /// there, and unauthenticated calls are audited there.
    pub fn bootstrap(&self) -> Tenant {
        self.core.deps.settings.tenancy.bootstrap
    }

    /// Token resolution, not an operation: the account a token names (None:
    /// the bootstrap account). UNAUTHENTICATED when it is unknown or not
    /// served by this process; the caller checks its status.
    pub async fn resolve(&self, name: Option<&str>) -> AppResult<Account> {
        let accounts = &self.core.deps.tenancy.accounts;
        let found = match name {
            None => accounts.get(self.bootstrap().account_id).await?,
            Some(n) => accounts.by_name(n).await?,
        };
        found
            .filter(|a| serves(&self.core, a))
            .ok_or_else(|| AppError::Unauthenticated("unknown account in token".into()))
    }

    /// The account `id` when this process serves it (job and data tokens).
    pub async fn served(&self, id: Uuid) -> AppResult<Account> {
        self.core
            .deps
            .tenancy
            .accounts
            .get(id)
            .await?
            .filter(|a| serves(&self.core, a))
            .ok_or_else(|| AppError::Unauthenticated("unknown account in token".into()))
    }

    /// The engines `account` may run: DuckDB always, plus its enabled
    /// add-ons (compute.engines). For the compute context's gate.
    pub async fn enabled_engines(&self, account: Uuid) -> AppResult<Vec<Engine>> {
        Ok(load(&self.core, account).await?.enabled_engines())
    }

    /// PERMISSION_DENIED unless `engine` is enabled for `account`
    /// (compute.rules: creating or starting a compute of a disabled add-on).
    pub async fn ensure_engine(&self, account: Uuid, engine: Engine) -> AppResult<()> {
        let a = load(&self.core, account).await?;
        if a.engine_enabled(engine) {
            return Ok(());
        }
        Err(AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: the {} engine is not enabled for this account; a platform admin enables add-on engines.",
            engine.as_str()
        )))
    }

    /// PERMISSION_DENIED unless `product` is enabled for the caller's
    /// account (product_rules). Every operation of a product calls it first.
    pub async fn ensure_product(&self, p: &Principal, product: Product) -> AppResult<()> {
        require_product(&load(&self.core, p.tenant.account_id).await?, product)
    }

    /// Products enabled for the caller's account, in a stable order.
    pub async fn products(&self, tenant: Tenant) -> AppResult<Vec<Product>> {
        Ok(load(&self.core, tenant.account_id).await?.products)
    }

    /// getAccountSummary: the calling account for its own admins.
    pub async fn summary(&self, p: &Principal) -> AppResult<AccountView> {
        let g = self.core.guard("getAccountSummary", p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let account = load(&self.core, p.tenant.account_id).await?;
        let usage = self.usage(account.id).await?;
        Ok(AccountView {
            account,
            workspace_count: usage.workspaces,
            usage: Some(usage),
        })
    }

    /// Startup: the bootstrap account, the managed plane and the
    /// account's provisioning (idempotent).
    pub async fn ensure_bootstrap(
        &self,
        seed: &provisioning::BootstrapAccount,
    ) -> AppResult<Account> {
        provisioning::ensure_bootstrap(&self.core, seed).await
    }

    /// Workspaces of `account`, those created in the last 24 hours and the
    /// workers its running managed computes count against the quota.
    pub(crate) async fn usage(&self, account: Uuid) -> AppResult<Usage> {
        usage(&self.core, account).await
    }
}

pub(crate) async fn usage(core: &Core, account: Uuid) -> AppResult<Usage> {
    let since = core.now() - Duration::hours(CREATION_WINDOW_HOURS);
    let (workspaces, workspaces_created_last_24h) =
        core.deps.tenancy.accounts.usage(account, since).await?;
    let running_workers = core.deps.compute.configured_workers(account, None).await?;
    Ok(Usage {
        workspaces,
        workspaces_created_last_24h,
        running_workers,
    })
}
