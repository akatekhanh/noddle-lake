//! Catalog use cases, one service per area. Services take a Principal and a
//! request, decide every access through `access` (catalog_access), enforce
//! the operation's declared checks through the kernel guard, and talk only to
//! ports (never to adapters or framework crates).

pub mod access;
pub mod bindings;
pub mod browse;
pub mod catalog_drop;
pub mod catalogs;
pub mod credentials;
pub mod foreign;
pub mod foreign_listing;
pub mod foreign_managed;
pub mod iceberg;
pub mod metric_views;
pub mod objects;
pub mod permissions;
pub mod policies;
pub mod resolve;
pub mod system;

use std::sync::Arc;

use lake_kernel::application::{AppResult, Governance, Guard};
use lake_kernel::domain::{Principal, Tenant};
use lake_kernel::ports::{Authorizer, Clock, IdGenerator, UnitOfWork};

use crate::domain::StorageLayout;
use crate::ports::{CatalogUnitOfWork, CatalogUnitOfWorkFactory, CredentialVendor, MetadataStore};

/// Settings the catalog use cases need (no secrets).
#[derive(Clone, Debug)]
pub struct CatalogSettings {
    /// Bucket of managed storage.
    pub bucket: String,
    /// Candidates examined per list request before a page is returned (AC-LIST-01).
    pub list_scan_budget: usize,
}

/// Everything the catalog services depend on, as ports.
pub struct CatalogDeps {
    pub uow: Arc<dyn CatalogUnitOfWorkFactory>,
    pub vendor: Arc<dyn CredentialVendor>,
    pub metadata: Arc<dyn MetadataStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub settings: CatalogSettings,
}

/// Shared state of every catalog service.
pub struct Core {
    deps: CatalogDeps,
    governance: Arc<Governance>,
    layout: StorageLayout,
}

impl Core {
    fn new(deps: CatalogDeps, governance: Arc<Governance>) -> Self {
        let layout = StorageLayout {
            bucket: deps.settings.bucket.clone(),
        };
        Core {
            deps,
            governance,
            layout,
        }
    }

    /// The guard of one catalog operation, after the workspace gate (AC-WS-01).
    async fn guard<'a>(
        &'a self,
        op: &'static str,
        principal: &'a Principal,
    ) -> AppResult<Guard<'a>> {
        let declaration = access::declaration(op)?;
        self.governance.guard(declaration, principal).await
    }

    fn authorizer(&self) -> &dyn Authorizer {
        self.governance.authorizer()
    }

    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn CatalogUnitOfWork>> {
        self.deps.uow.begin(tenant).await
    }

    /// Commit rows and outbox together, then apply the tuples before the
    /// caller gets an answer (data_paths.grant_change).
    async fn commit(&self, uow: Box<dyn CatalogUnitOfWork>, tenant: Tenant) -> AppResult<()> {
        let uow: Box<dyn UnitOfWork> = uow;
        self.governance.commit(uow, tenant).await
    }

    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.deps.clock.now()
    }

    fn new_id(&self) -> uuid::Uuid {
        self.deps.ids.new_id()
    }
}

/// The catalog services the metastore's adapters call.
#[derive(Clone)]
pub struct CatalogServices {
    pub catalogs: catalogs::CatalogService,
    pub bindings: bindings::BindingService,
    pub permissions: permissions::PermissionService,
    pub credentials: credentials::CredentialService,
    pub iceberg: iceberg::IcebergService,
    pub policies: policies::PolicyService,
    pub objects: objects::ObjectService,
    /// Metric views (phase 15).
    pub metric_views: metric_views::MetricViewService,
}

impl CatalogServices {
    /// Wire every catalog service over `deps`; `governance` is shared with
    /// the other contexts so one freshness window covers every tuple change.
    pub fn new(deps: CatalogDeps, governance: Arc<Governance>) -> Self {
        let core = Arc::new(Core::new(deps, governance));
        CatalogServices {
            catalogs: catalogs::CatalogService::new(core.clone()),
            bindings: bindings::BindingService::new(core.clone()),
            permissions: permissions::PermissionService::new(core.clone()),
            credentials: credentials::CredentialService::new(core.clone()),
            iceberg: iceberg::IcebergService::new(core.clone()),
            policies: policies::PolicyService::new(core.clone()),
            metric_views: metric_views::MetricViewService::new(core.clone()),
            objects: objects::ObjectService::new(core),
        }
    }
}
