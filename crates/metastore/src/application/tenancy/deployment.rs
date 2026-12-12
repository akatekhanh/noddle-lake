//! A byoc deployment's side of the platform link (offerings.byoc,
//! AC-TEN-06): it pulls its account record from the platform, enforces the
//! status, quotas, products and engines it holds, and pushes back version,
//! health and usage only. The platform never calls a deployment.

use std::sync::Arc;

use serde_json::json;

use super::super::Core;
use super::super::bootstrap::Admins;
use super::provisioning::provision;
use super::{load, usage};
use crate::domain::Account;
use crate::ports::{HealthReport, PlatformLink};
use lake_kernel::application::{AppError, AppResult};

#[derive(Clone)]
pub struct DeploymentService {
    core: Arc<Core>,
}

/// The fields the platform owns (tenancy.rules: the platform is the source
/// of truth for an account's record, mode and quotas).
fn apply(local: &Account, record: &Account) -> Account {
    Account {
        display_name: record.display_name.clone(),
        status: record.status,
        suspended_at: record.suspended_at,
        region: record.region.clone().or_else(|| local.region.clone()),
        first_admin: record
            .first_admin
            .clone()
            .or_else(|| local.first_admin.clone()),
        quotas: record.quotas,
        products: record.products.clone(),
        engines: record.engines.clone(),
        ..local.clone()
    }
}

impl DeploymentService {
    pub(in crate::application) fn new(core: Arc<Core>) -> Self {
        DeploymentService { core }
    }

    /// One pull and report. A suspension on the platform takes effect
    /// here; a first admin new to this deployment gets its relations.
    pub async fn pull_once(&self, link: &dyn PlatformLink) -> AppResult<()> {
        let bootstrap = self.core.deps.settings.tenancy.bootstrap;
        let record = link.record().await?;
        if record.id != bootstrap.account_id {
            return Err(AppError::internal(format!(
                "the platform answered for account {}, this deployment serves {}",
                record.id, bootstrap.account_id
            )));
        }
        let local = load(&self.core, bootstrap.account_id).await?;
        let next = apply(&local, &record);
        self.save(&local, &next).await?;
        link.report(&self.health(&next).await?).await
    }

    /// Store the pulled record; a first admin new to this deployment gets
    /// its relations.
    async fn save(&self, local: &Account, next: &Account) -> AppResult<()> {
        if next == local {
            return Ok(());
        }
        self.core.deps.tenancy.accounts.update(next).await?;
        if next.status != local.status {
            tracing::info!(
                status = next.status.as_str(),
                "account status from the platform"
            );
        }
        let Some(admin) = next.first_admin.as_ref() else {
            return Ok(());
        };
        if next.first_admin == local.first_admin {
            return Ok(());
        }
        let admins = Admins {
            account: vec![admin.clone()],
            metastore: vec![admin.clone()],
        };
        provision(&self.core, next, &admins, "system")
            .await
            .map(drop)
    }

    /// What the deployment tells the platform: counts only, no names.
    async fn health(&self, account: &Account) -> AppResult<HealthReport> {
        let used = usage(&self.core, account.id).await?;
        let connected = i64::try_from(self.core.deps.agents.connected().len()).unwrap_or(i64::MAX);
        Ok(HealthReport {
            version: self.core.deps.settings.tenancy.version.clone(),
            healthy: true,
            workspace_count: Some(used.workspaces),
            connected_agents: Some(connected),
            usage: Some(json!({
                "workspaces": used.workspaces,
                "workspaces_created_last_24h": used.workspaces_created_last_24h,
                "running_workers": used.running_workers,
            })),
        })
    }
}
