//! Use cases, one service per area. Services take a Principal and a request,
//! enforce the operation's declared checks through the Authorizer port, and
//! talk only to ports (never to adapters or framework crates).

pub mod account;
pub mod authz;
pub mod bindings;
pub mod bootstrap;
pub mod catalogs;
pub mod credentials;
pub mod error;
pub mod groups;
pub mod iceberg;
pub mod jobs;
pub mod oltp;
pub mod paging;
pub mod permissions;
pub mod policies;
mod resolve;
pub mod scheduler;
pub mod serving;
mod subjects;
pub mod workspaces;

#[cfg(test)]
mod tests;

use std::sync::Arc;

pub use error::{AppError, AppResult, Missing};

use crate::domain::{DeploymentMode, Principal, StorageLayout, Tenant};
use crate::ports::{
    AgentDirectory, Authorizer, Clock, CredentialVendor, IdGenerator, JobQueue, MetadataStore,
    OutboxRelay, TokenSigner, UnitOfWork, UnitOfWorkFactory,
};
use authz::{Freshness, Guard};

/// Settings the use cases need (no secrets).
#[derive(Clone, Debug)]
pub struct Settings {
    pub bucket: String,
    /// Candidates examined per list request before a page is returned (AC-LIST-01).
    pub list_scan_budget: usize,
    /// How long checks use higher consistency after a tuple change.
    pub fresh_window_secs: i64,
    /// Query gateway URL handed out with data tokens.
    pub gateway_url: String,
    /// Agent lease length; heartbeats come every third of it.
    pub lease_secs: i64,
    /// Lifetime of the catalog token a claimed job carries.
    pub job_token_ttl_secs: i64,
    /// Reported by getDataPlanes.
    pub deployment_mode: DeploymentMode,
}

/// Everything the services depend on, as ports.
pub struct Deps {
    pub uow: Arc<dyn UnitOfWorkFactory>,
    pub relay: Arc<dyn OutboxRelay>,
    pub authorizer: Arc<dyn Authorizer>,
    pub vendor: Arc<dyn CredentialVendor>,
    pub metadata: Arc<dyn MetadataStore>,
    pub queue: Arc<dyn JobQueue>,
    pub tokens: Arc<dyn TokenSigner>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    /// Agents connected to the agent stream (getDataPlanes).
    pub agents: Arc<dyn AgentDirectory>,
    pub settings: Settings,
}

/// Shared state of every service.
pub struct Core {
    deps: Deps,
    freshness: Freshness,
    layout: StorageLayout,
}

impl Core {
    fn new(deps: Deps) -> Self {
        let freshness = Freshness::new(
            deps.clock.clone(),
            chrono::Duration::seconds(deps.settings.fresh_window_secs),
        );
        let layout = StorageLayout {
            bucket: deps.settings.bucket.clone(),
        };
        Core {
            deps,
            freshness,
            layout,
        }
    }

    /// The guard of one operation, after the workspace gate (AC-WS-01).
    async fn guard<'a>(
        &'a self,
        op: &'static str,
        principal: &'a Principal,
    ) -> AppResult<Guard<'a>> {
        let guard = Guard::new(
            self.deps.authorizer.as_ref(),
            &self.freshness,
            op,
            principal,
        )?;
        guard.gate().await?;
        Ok(guard)
    }

    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn UnitOfWork>> {
        self.deps.uow.begin(tenant).await
    }

    /// Commit rows and outbox together, then apply the tuples before the
    /// caller gets an answer (data_paths.grant_change).
    async fn commit(&self, uow: Box<dyn UnitOfWork>, tenant: Tenant) -> AppResult<()> {
        uow.commit().await?;
        self.deps.relay.flush(tenant.account_id).await?;
        self.freshness.touch();
        Ok(())
    }

    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.deps.clock.now()
    }

    fn new_id(&self) -> uuid::Uuid {
        self.deps.ids.new_id()
    }
}

/// The application facade the adapters call.
#[derive(Clone)]
pub struct Services {
    pub account: account::AccountService,
    pub catalogs: catalogs::CatalogService,
    pub bindings: bindings::BindingService,
    pub permissions: permissions::PermissionService,
    pub credentials: credentials::CredentialService,
    pub iceberg: iceberg::IcebergService,
    pub jobs: jobs::JobService,
    pub workspaces: workspaces::WorkspaceService,
    pub groups: groups::GroupService,
    pub serving: serving::ServingService,
    pub policies: policies::PolicyService,
    pub oltp: oltp::OltpService,
    pub scheduler: scheduler::SchedulerService,
    pub bootstrap: bootstrap::BootstrapService,
}

impl Services {
    pub fn new(deps: Deps) -> Self {
        let core = Arc::new(Core::new(deps));
        Services {
            account: account::AccountService::new(core.clone()),
            catalogs: catalogs::CatalogService::new(core.clone()),
            bindings: bindings::BindingService::new(core.clone()),
            permissions: permissions::PermissionService::new(core.clone()),
            credentials: credentials::CredentialService::new(core.clone()),
            iceberg: iceberg::IcebergService::new(core.clone()),
            jobs: jobs::JobService::new(core.clone()),
            workspaces: workspaces::WorkspaceService::new(core.clone()),
            groups: groups::GroupService::new(core.clone()),
            serving: serving::ServingService::new(core.clone()),
            policies: policies::PolicyService::new(core.clone()),
            oltp: oltp::OltpService::new(core.clone()),
            scheduler: scheduler::SchedulerService::new(core.clone()),
            bootstrap: bootstrap::BootstrapService::new(core),
        }
    }
}
