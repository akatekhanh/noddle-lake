//! The platform plane (business-spec tenancy, ADR-024): platform admins
//! list, create, suspend and reactivate accounts and change their quotas,
//! products and engines; byoc deployments pull their record and push
//! health. Platform admins hold no relation in any account, so these
//! operations run no workspace gate and ask no authorization store:
//! `check platform <staff role>` is answered from the staff lists
//! (authz::PLATFORM_OPERATION_CHECKS, platform::staff). Responses carry
//! account records only - never an account's catalogs, identities, jobs or
//! audit events. Every staff change is in the platform audit log and the
//! account's (phase 11).

use std::sync::Arc;

use sha2::{Digest, Sha256};
use uuid::Uuid;

use serde_json::{Value, json};

use super::Core;
use super::bootstrap::Admins;
use super::platform::staff::{Change, guard, record};
use super::tenancy::provisioning::provision;
use super::tenancy::{AccountView, load, usage};
use crate::domain::platform_ops::staff::StaffRole;
use crate::domain::tenancy::{parse_engines, parse_products, validate_account_name};
use crate::domain::{Account, AccountStatus, DeploymentMode, DeploymentState, Product, Quotas};
use crate::ports::HealthReport;
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing, PageRequest};
use lake_kernel::domain::PrincipalName;

/// Most accounts on one page of listAccounts.
pub const MAX_ACCOUNTS_PAGE: usize = 100;

/// getPlatformPrincipal's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformPrincipal {
    pub name: String,
    pub platform_admin: bool,
    /// Phase 11 staff roles (platform_operations.staff_roles).
    pub roles: Vec<StaffRole>,
}

/// Quota fields of a request; absent ones keep their value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuotaChange {
    pub max_workspaces: Option<i64>,
    pub workspace_creations_per_day: Option<i64>,
    pub max_running_workers: Option<i64>,
}

/// createAccount's request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewAccount {
    pub name: String,
    pub display_name: Option<String>,
    pub region: Option<String>,
    pub deployment_mode: Option<String>,
    pub first_admin: String,
    pub quotas: Option<QuotaChange>,
    pub products: Option<Vec<String>>,
    pub engines: Option<Vec<String>>,
}

/// updateAccount's request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountChange {
    pub display_name: Option<String>,
    pub status: Option<String>,
    pub quotas: Option<QuotaChange>,
    pub products: Option<Vec<String>>,
    pub engines: Option<Vec<String>>,
}

/// createAccount's answer: a byoc account's deployment token is shown once.
#[derive(Clone, Debug, PartialEq)]
pub struct CreatedAccount {
    pub view: AccountView,
    pub deployment_token: Option<String>,
}

#[derive(Clone)]
pub struct PlatformService {
    core: Arc<Core>,
}

/// SHA-256 (hex) of a deployment token: only the hash is stored.
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Constant-time equality of two hashes.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

impl PlatformService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        PlatformService { core }
    }

    /// Whether this process is a platform plane (a byoc deployment is not:
    /// it answers no /1.0/platform operation).
    pub fn serves_platform(&self) -> bool {
        self.core.deps.settings.deployment_mode != DeploymentMode::Byoc
    }

    /// The declared staff check of a platform operation; the caller's roles.
    fn guard(&self, op: &'static str, caller: &str) -> AppResult<Vec<StaffRole>> {
        guard(&self.core, op, caller)
    }

    /// getPlatformPrincipal.
    pub fn me(&self, caller: &str) -> AppResult<PlatformPrincipal> {
        let roles = self.guard("getPlatformPrincipal", caller)?;
        Ok(PlatformPrincipal {
            name: caller.to_string(),
            platform_admin: roles.contains(&StaffRole::PlatformAdmin),
            roles,
        })
    }

    async fn view(&self, account: Account) -> AppResult<AccountView> {
        if let Some(d) = &account.deployment {
            let workspace_count = d.workspace_count.unwrap_or(0);
            return Ok(AccountView {
                account,
                workspace_count,
                usage: None,
            });
        }
        let used = usage(&self.core, account.id).await?;
        Ok(AccountView {
            account,
            workspace_count: used.workspaces,
            usage: Some(used),
        })
    }

    /// listAccounts: by name, optionally of one status.
    pub async fn list(
        &self,
        caller: &str,
        status: Option<&str>,
        page: PageRequest,
    ) -> AppResult<(Vec<AccountView>, Option<String>)> {
        self.guard("listAccounts", caller)?;
        let status = status.map(AccountStatus::parse).transpose()?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_ACCOUNTS_PAGE,
            MAX_ACCOUNTS_PAGE,
        )?;
        while let Some(n) = cur.next_fetch() {
            let rows = self
                .core
                .deps
                .tenancy
                .accounts
                .list(status, cur.after(), n)
                .await?;
            let views: Vec<AccountView> = rows
                .into_iter()
                .map(|r| AccountView {
                    usage: None,
                    workspace_count: r.workspace_count,
                    account: r.account,
                })
                .collect();
            let all = vec![true; views.len()];
            cur.absorb(views, all, n, |v| v.account.name.clone());
        }
        Ok(cur.finish())
    }

    /// getAccount.
    pub async fn get(&self, caller: &str, id: &str) -> AppResult<AccountView> {
        self.guard("getAccount", caller)?;
        let account = self.find(id).await?;
        self.view(account).await
    }

    async fn find(&self, id: &str) -> AppResult<Account> {
        let uuid = Uuid::parse_str(id).map_err(|_| AppError::not_found(Missing::Account, id))?;
        load(&self.core, uuid).await
    }

    /// createAccount: provisions a saas or hybrid account here; a byoc
    /// account is a record whose deployment provisions itself on its first
    /// pull, with a deployment token shown once.
    pub async fn create(&self, caller: &str, req: &NewAccount) -> AppResult<CreatedAccount> {
        let roles = self.guard("createAccount", caller)?;
        let mut account = self.new_account(req)?;
        // Checked again by the insert; this one only spares an orphan store.
        if self
            .core
            .deps
            .tenancy
            .accounts
            .by_name(&account.name)
            .await?
            .is_some()
        {
            return Err(AppError::AlreadyExists(format!(
                "ALREADY_EXISTS: an account named {} exists (names are never reused)",
                account.name
            )));
        }
        let token = (account.mode == DeploymentMode::Byoc).then(|| {
            format!(
                "{}{}",
                self.core.new_id().simple(),
                self.core.new_id().simple()
            )
        });
        if account.mode != DeploymentMode::Byoc {
            account.fga_store = Some(
                self.core
                    .deps
                    .tenancy
                    .stores
                    .create_store(&account.name)
                    .await?,
            );
        }
        let hash = token.as_deref().map(token_hash);
        self.core
            .deps
            .tenancy
            .accounts
            .insert(&account, hash.as_deref())
            .await?;
        if account.mode != DeploymentMode::Byoc {
            let admins = Admins {
                account: vec![req.first_admin.clone()],
                metastore: vec![req.first_admin.clone()],
            };
            account = provision(&self.core, &account, &admins, caller).await?;
            // identity.onboarding: its Organization and first admin's invitation.
            super::signin::onboarding::onboard_account(&self.core, &account).await?;
        }
        let change = Change {
            account: Some(account.id),
            after: Some(record_json(&account)),
            ..Default::default()
        };
        record(&self.core, (caller, &roles), "createAccount", change).await?;
        Ok(CreatedAccount {
            view: self.view(account).await?,
            deployment_token: token,
        })
    }

    /// Validate a createAccount request into an active account record.
    fn new_account(&self, req: &NewAccount) -> AppResult<Account> {
        validate_account_name(&req.name)?;
        let first_admin = PrincipalName::parse(&req.first_admin)?.into_string();
        let mode = match &req.deployment_mode {
            None => DeploymentMode::Saas,
            Some(m) => DeploymentMode::parse(m)?,
        };
        self.check_mode(mode)?;
        let q = req.quotas.unwrap_or_default();
        let quotas = Quotas::default()
            .with(q.max_workspaces, q.workspace_creations_per_day)?
            .with_workers(q.max_running_workers)?;
        let products = match &req.products {
            None => Product::ALL.to_vec(),
            Some(p) => parse_products(p)?,
        };
        let engines = parse_engines(req.engines.as_deref().unwrap_or_default())?;
        let byoc = mode == DeploymentMode::Byoc;
        Ok(Account {
            id: self.core.new_id(),
            name: req.name.clone(),
            display_name: req.display_name.clone(),
            status: AccountStatus::Active,
            suspended_at: None,
            mode,
            region: req.region.clone(),
            first_admin: Some(first_admin),
            quotas,
            products,
            engines,
            fga_store: None,
            default_workspace_id: None,
            created_at: self.core.now(),
            deployment: byoc.then(|| DeploymentState {
                release_channel: "stable".into(),
                ..DeploymentState::default()
            }),
        })
    }

    /// What this platform process can host: a hybrid process hybrid and
    /// byoc accounts; a saas one saas and byoc, and hybrid only when it
    /// signs storage grants (LAKE_GRANT_SIGNING_KEY).
    fn check_mode(&self, mode: DeploymentMode) -> AppResult<()> {
        let settings = &self.core.deps.settings;
        let ok = match (settings.deployment_mode, mode) {
            (_, DeploymentMode::Byoc) => settings.deployment_mode != DeploymentMode::Byoc,
            (DeploymentMode::Saas, DeploymentMode::Saas) => true,
            (DeploymentMode::Saas, DeploymentMode::Hybrid) => settings.tenancy.hosts_hybrid,
            (DeploymentMode::Hybrid, DeploymentMode::Hybrid) => true,
            _ => false,
        };
        if ok {
            return Ok(());
        }
        Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: this {} platform cannot host {} accounts",
            settings.deployment_mode.as_str(),
            mode.as_str()
        )))
    }

    /// updateAccount: status, display name, quotas, products, engines.
    pub async fn update(
        &self,
        caller: &str,
        id: &str,
        change: &AccountChange,
    ) -> AppResult<AccountView> {
        let roles = self.guard("updateAccount", caller)?;
        let mut account = self.find(id).await?;
        let before = record_json(&account);
        if let Some(s) = &change.status {
            account.set_status(status_change(&account, s)?, self.core.now());
        }
        if let Some(d) = &change.display_name {
            account.display_name = Some(d.clone());
        }
        if let Some(q) = change.quotas {
            account.quotas = account
                .quotas
                .with(q.max_workspaces, q.workspace_creations_per_day)?
                .with_workers(q.max_running_workers)?;
        }
        if let Some(p) = &change.products {
            account.products = parse_products(p)?;
        }
        if let Some(e) = &change.engines {
            account.engines = parse_engines(e)?;
        }
        self.core.deps.tenancy.accounts.update(&account).await?;
        let audit = Change {
            account: Some(account.id),
            target: None,
            before: Some(before),
            after: Some(record_json(&account)),
        };
        record(&self.core, (caller, &roles), "updateAccount", audit).await?;
        self.view(account).await
    }

    /// The byoc account `id` when `token` is its deployment token;
    /// UNAUTHENTICATED otherwise (any other account or token).
    async fn deployment(&self, id: &str, token: &str) -> AppResult<Account> {
        let refused = || AppError::Unauthenticated("not this deployment's token".into());
        let uuid = Uuid::parse_str(id).map_err(|_| refused())?;
        let accounts = &self.core.deps.tenancy.accounts;
        let stored = accounts.token_hash(uuid).await?.ok_or_else(refused)?;
        if !same(&stored, &token_hash(token)) {
            return Err(refused());
        }
        accounts.get(uuid).await?.ok_or_else(refused)
    }

    /// getDeploymentRecord: the record a byoc deployment pulls (its status
    /// and quotas included, also while suspended); the pull is its
    /// last_seen_at.
    pub async fn deployment_record(&self, id: &str, token: &str) -> AppResult<AccountView> {
        self.guard("getDeploymentRecord", "")?;
        let account = self.deployment(id, token).await?;
        let now = self.core.now();
        let accounts = &self.core.deps.tenancy.accounts;
        accounts.record_deployment(account.id, now, None).await?;
        let account = load(&self.core, account.id).await?;
        self.view(account).await
    }

    /// reportDeploymentHealth: version, health and usage only.
    pub async fn report(&self, id: &str, token: &str, report: &HealthReport) -> AppResult<()> {
        self.guard("reportDeploymentHealth", "")?;
        let account = self.deployment(id, token).await?;
        if report.version.is_empty() || report.version.len() > 64 {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: version must be 1 to 64 characters",
            ));
        }
        self.core
            .deps
            .tenancy
            .accounts
            .record_deployment(account.id, self.core.now(), Some(report))
            .await
    }
}

/// The status updateAccount may set: trial, active or suspended, and not
/// on a closing or deleted account (lifecycle: the closure operations move
/// those).
fn status_change(account: &Account, raw: &str) -> AppResult<AccountStatus> {
    let to = AccountStatus::parse(raw)?;
    let lifecycle = |s| matches!(s, AccountStatus::Closing | AccountStatus::Deleted);
    if lifecycle(to) || lifecycle(account.status) {
        return Err(AppError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: account {} is {}; closing and deleting go through the closure operations.",
            account.name,
            account.status.as_str()
        )));
    }
    Ok(to)
}

/// The record fields a staff change shows before and after (no secrets).
fn record_json(a: &Account) -> Value {
    json!({
        "name": a.name,
        "display_name": a.display_name,
        "status": a.status.as_str(),
        "quotas": {
            "max_workspaces": a.quotas.max_workspaces,
            "workspace_creations_per_day": a.quotas.workspace_creations_per_day,
            "max_running_workers": a.quotas.max_running_workers,
        },
        "products": a.products.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        "engines": a.engines.iter().map(|e| e.as_str()).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_hashes_compare_in_constant_time() {
        let h = token_hash("abc");
        assert_eq!(h.len(), 64);
        assert!(same(&h, &token_hash("abc")));
        assert!(!same(&h, &token_hash("abd")));
        assert!(!same(&h, "short"));
    }
}
