//! Use cases, one service per area. Services take a Principal and a request,
//! enforce the operation's declared checks through the Authorizer port, and
//! talk only to ports (never to adapters or framework crates).

pub mod authz;
pub mod bootstrap;
pub mod catalogs;
pub mod credentials;
pub mod error;
pub mod iceberg;
pub mod jobs;
pub mod paging;
pub mod permissions;
mod resolve;

#[cfg(test)]
mod tests;

use std::sync::Arc;

pub use error::{AppError, AppResult, Missing};

use crate::domain::{Principal, StorageLayout, Tenant};
use crate::ports::{
    Authorizer, Clock, CredentialVendor, IdGenerator, MetadataStore, OutboxRelay, UnitOfWork,
    UnitOfWorkFactory,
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
}

/// Everything the services depend on, as ports.
pub struct Deps {
    pub uow: Arc<dyn UnitOfWorkFactory>,
    pub relay: Arc<dyn OutboxRelay>,
    pub authorizer: Arc<dyn Authorizer>,
    pub vendor: Arc<dyn CredentialVendor>,
    pub metadata: Arc<dyn MetadataStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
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

    fn guard<'a>(&'a self, op: &'static str, principal: &'a Principal) -> AppResult<Guard<'a>> {
        Guard::new(
            self.deps.authorizer.as_ref(),
            &self.freshness,
            op,
            principal,
        )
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
}

/// The application facade the HTTP adapter calls.
#[derive(Clone)]
pub struct Services {
    pub catalogs: catalogs::CatalogService,
    pub permissions: permissions::PermissionService,
    pub credentials: credentials::CredentialService,
    pub iceberg: iceberg::IcebergService,
    pub jobs: jobs::JobService,
    pub bootstrap: bootstrap::BootstrapService,
}

impl Services {
    pub fn new(deps: Deps) -> Self {
        let core = Arc::new(Core::new(deps));
        Services {
            catalogs: catalogs::CatalogService::new(core.clone()),
            permissions: permissions::PermissionService::new(core.clone()),
            credentials: credentials::CredentialService::new(core.clone()),
            iceberg: iceberg::IcebergService::new(core.clone()),
            jobs: jobs::JobService::new(core.clone()),
            bootstrap: bootstrap::BootstrapService::new(core),
        }
    }
}
