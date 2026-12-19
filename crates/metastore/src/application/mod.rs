//! Use cases of the contexts that are not the catalog, one service per area,
//! and the facade that wires them with lake-catalog's services. Services
//! take a Principal and a request, enforce the operation's declared checks
//! through the kernel guard, and talk only to ports (never to adapters or
//! framework crates).

pub mod account;
pub mod accounts;
pub mod ai;
pub mod ai_functions;
pub mod audit;
pub mod authz;
pub mod bootstrap;
pub mod compute;
pub mod dashboards;
pub mod gateway;
pub mod gateway_foreign;
pub mod groups;
pub mod identity;
pub mod insights;
pub mod jobs;
pub mod metastores;
pub mod oltp;
pub mod platform;
pub mod qa_spaces;
pub mod quality;
pub mod scheduler;
pub mod search;
pub mod serving;
pub mod signin;
pub mod stream;
pub mod system;
pub mod tenancy;
pub mod workflows;
pub mod workspaces;
pub mod wsobjects;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use async_trait::async_trait;
use lake_catalog::application::{
    CatalogDeps, CatalogServices, CatalogSettings, bindings, catalogs, credentials, iceberg,
    objects, permissions, policies,
};
use lake_catalog::domain::StorageLayout;
use lake_catalog::ports::{
    CatalogUnitOfWork, CatalogUnitOfWorkFactory, CredentialVendor, MetadataStore,
};
use lake_kernel::application::{AppResult, Governance, Guard};
use lake_kernel::domain::{Principal, Tenant};
use lake_kernel::ports::{Authorizer, Clock, IdGenerator, OutboxRelay};

use crate::domain::DeploymentMode;
use crate::ports::{
    AccountStore, AgentDirectory, AuditLog, AuthzStores, ComputeFleet, DataPlaneStore, JobQueue,
    SystemTableStore, TimeZones, TokenSigner, UnitOfWork, UnitOfWorkFactory, WorkflowSchedule,
};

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
    /// AI gateway URL handed out with data tokens to accounts with the ai
    /// product (LAKE_AI_GATEWAY_URL, phase 10).
    pub ai_gateway_url: String,
    /// Agent lease length; heartbeats come every third of it.
    pub lease_secs: i64,
    /// Lifetime of the catalog token a claimed job carries.
    pub job_token_ttl_secs: i64,
    /// The process's mode (LAKE_DEPLOYMENT_MODE): which accounts it serves.
    pub deployment_mode: DeploymentMode,
    /// Seconds between system-table export runs; 0 turns the export off.
    pub system_export_interval_secs: u64,
    /// Days the live audit log keeps events that reached access.audit.
    pub audit_retention_days: i64,
    /// Phase 5: the platform plane and the bootstrap account.
    pub tenancy: TenancySettings,
    /// The metastore's public base URL, for attached engines (getComputeConnection).
    pub public_url: String,
}

/// Tenancy settings (ADR-024; no secrets).
#[derive(Clone, Debug)]
pub struct TenancySettings {
    /// LAKE_PLATFORM_ADMINS: names `devplatform:` tokens may carry.
    pub platform_admins: Vec<String>,
    /// The account tokens without an account part act in (the dev
    /// bootstrap's, or a byoc deployment's own), and its default workspace.
    pub bootstrap: lake_kernel::domain::Tenant,
    /// Whether a saas process signs storage grants and relays metadata,
    /// so it can host hybrid accounts (LAKE_GRANT_SIGNING_KEY set).
    pub hosts_hybrid: bool,
    /// This build's version, reported by a byoc deployment.
    pub version: String,
    /// Phase 11 staff roles other than PLATFORM_ADMIN (LAKE_PLATFORM_ADMINS
    /// above): LAKE_PLATFORM_BILLING_ADMINS, LAKE_PLATFORM_SUPPORT,
    /// LAKE_PLATFORM_VIEWERS. Its platform_admins list is not read.
    pub staff: crate::domain::platform_ops::staff::StaffDirectory,
}

/// The tenancy context's ports.
pub struct TenancyPorts {
    pub accounts: Arc<dyn AccountStore>,
    pub planes: Arc<dyn DataPlaneStore>,
    pub stores: Arc<dyn AuthzStores>,
}

/// The platform's own records (phase 11, platform_operations).
pub struct PlatformPorts {
    pub usage: Arc<dyn crate::ports::UsageLedger>,
    pub staff: Arc<dyn crate::ports::StaffRecords>,
    pub fleet: Arc<dyn crate::ports::FleetRecords>,
    /// The account purge's adapters (ADR-039); None without a lake_purger
    /// login.
    pub purge: Option<platform::purge::PurgePorts>,
    /// Billing's store, payment provider and settings (ADR-034).
    pub billing: lake_billing::application::BillingPorts,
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
    /// The append-only audit log (request path).
    pub audit: Arc<dyn AuditLog>,
    /// The system tables' sources and export cursors (scheduler role).
    pub system: Arc<dyn SystemTableStore>,
    /// Accounts, data planes and authorization stores (phase 5).
    pub tenancy: TenancyPorts,
    /// Usage ledger, staff records and fleet records (phase 11).
    pub platform: PlatformPorts,
    /// Every tenant's computes, as the scheduler sees them.
    pub compute: Arc<dyn ComputeFleet>,
    /// Every tenant's database instances due a backup (phase 8).
    pub oltp_fleet: Arc<dyn crate::ports::OltpFleet>,
    /// Due workflow schedules and active runs, as the scheduler sees them.
    pub workflow_schedule: Arc<dyn WorkflowSchedule>,
    /// Every tenant's continuous vector indexes (phase 10).
    pub ai_fleet: Arc<dyn crate::ports::AiFleet>,
    /// Every tenant's deleted secret scopes and connections (the query
    /// gateways remove their values).
    pub secret_tombstones: Arc<dyn crate::ports::SecretTombstones>,
    /// Every tenant's pending foreign catalog listings (ADR-032; the query
    /// gateways list the remote databases).
    pub foreign_sync: Arc<dyn crate::ports::ForeignSyncQueue>,
    /// Due quality monitors and active refreshes, as the scheduler sees
    /// them (phase 17).
    pub quality_schedule: Arc<dyn crate::ports::QualitySchedule>,
    /// The timezone database cron triggers are evaluated in.
    pub zones: Arc<dyn TimeZones>,
    /// Sign-in (ADR-016): the token exchange, the identity provider's
    /// admin API and the account picker's email index.
    pub auth: signin::AuthPorts,
    pub settings: Settings,
}

/// Shared state of every service of this crate.
pub struct Core {
    deps: Deps,
    governance: Arc<Governance>,
    layout: StorageLayout,
    /// Wakes the workflow engine (a task job ended, a run changed).
    workflow_wake: tokio::sync::Notify,
}

impl Core {
    fn new(deps: Deps, governance: Arc<Governance>) -> Self {
        let layout = StorageLayout {
            bucket: deps.settings.bucket.clone(),
        };
        Core {
            deps,
            governance,
            layout,
            workflow_wake: tokio::sync::Notify::new(),
        }
    }

    /// Wake the workflow engine now instead of at its next interval.
    fn wake_workflows(&self) {
        self.workflow_wake.notify_one();
    }

    /// The guard of one operation, after the workspace gate (AC-WS-01).
    async fn guard<'a>(
        &'a self,
        op: &'static str,
        principal: &'a Principal,
    ) -> AppResult<Guard<'a>> {
        let declaration = authz::declaration(op)?;
        self.governance.guard(declaration, principal).await
    }

    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn UnitOfWork>> {
        self.deps.uow.begin(tenant).await
    }

    /// Commit rows and outbox together, then apply the tuples before the
    /// caller gets an answer (data_paths.grant_change).
    async fn commit(&self, uow: Box<dyn UnitOfWork>, tenant: Tenant) -> AppResult<()> {
        self.governance.commit(uow, tenant).await
    }

    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.deps.clock.now()
    }

    fn new_id(&self) -> uuid::Uuid {
        self.deps.ids.new_id()
    }
}

/// The guards, relay and freshness every service shares.
fn governance(deps: &Deps) -> Arc<Governance> {
    Arc::new(Governance::new(
        deps.authorizer.clone(),
        deps.relay.clone(),
        deps.clock.clone(),
        deps.settings.fresh_window_secs,
    ))
}

/// The metastore's units of work, handed to the catalog as its own.
struct CatalogWork(Arc<dyn UnitOfWorkFactory>);

#[async_trait]
impl CatalogUnitOfWorkFactory for CatalogWork {
    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn CatalogUnitOfWork>> {
        let uow: Box<dyn CatalogUnitOfWork> = self.0.begin(tenant).await?;
        Ok(uow)
    }
}

/// The catalog's share of the dependencies.
fn catalog_deps(deps: &Deps) -> CatalogDeps {
    CatalogDeps {
        uow: Arc::new(CatalogWork(deps.uow.clone())),
        vendor: deps.vendor.clone(),
        metadata: deps.metadata.clone(),
        clock: deps.clock.clone(),
        ids: deps.ids.clone(),
        settings: CatalogSettings {
            bucket: deps.settings.bucket.clone(),
            list_scan_budget: deps.settings.list_scan_budget,
        },
    }
}

/// The application facade the adapters call: lake-catalog's services and
/// this crate's, over one shared governance (guards, relay, freshness).
#[derive(Clone)]
pub struct Services {
    pub account: account::AccountService,
    pub platform: accounts::PlatformService,
    pub tenancy: tenancy::TenancyService,
    pub data_planes: tenancy::data_planes::DataPlaneService,
    pub deployment: tenancy::deployment::DeploymentService,
    pub metastores: metastores::MetastoreService,
    pub audit: audit::AuditService,
    pub system: system::SystemService,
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
    pub compute: compute::ComputeService,
    pub scheduler: scheduler::SchedulerService,
    pub workflows: workflows::WorkflowService,
    pub bootstrap: bootstrap::BootstrapService,
    /// Query history (phase 8).
    pub insights: insights::InsightsService,
    /// The query gateway's channel (phase 8).
    pub gateway: gateway::GatewayService,
    /// Serving endpoints, vector search, feature tables (phase 10).
    pub ai: ai::AiService,
    /// The workspace's AI function defaults (phase 14).
    pub ai_functions: ai_functions::AiFunctionService,
    /// Volumes, functions, models, credentials, locations, connections (phase 9).
    pub objects: objects::ObjectService,
    /// Users, service principals, rule sets, assignments, tokens (phase 9).
    pub identity: identity::IdentityService,
    /// The permissions API, compute policies, secret scopes (phase 9).
    pub workspace_objects: wsobjects::WorkspaceObjectService,
    /// Metering, staff, support access, lifecycle, notices, fleet (phase 11).
    pub ops: platform::PlatformOps,
    /// exchangeToken, listSignInAccounts, platform tokens (ADR-016).
    pub sign_in: signin::SignInService,
    /// searchObjects: catalog and AI object search (phase 14).
    pub search: search::SearchService,
    /// Dashboards (phase 15).
    pub dashboards: dashboards::DashboardService,
    /// Metric views (phase 15, P15a).
    pub metric_views: lake_catalog::application::metric_views::MetricViewService,
    /// Q&A spaces (phase 16).
    pub qa_spaces: qa_spaces::QaSpaceService,
    /// Quality monitors (phase 17, P17b).
    pub quality: quality::QualityService,
}

impl Services {
    pub fn new(deps: Deps) -> Self {
        let governance = governance(&deps);
        let catalog = CatalogServices::new(catalog_deps(&deps), governance.clone());
        let core = Arc::new(Core::new(deps, governance));
        let serving = serving::ServingService::new(core.clone());
        let oltp = oltp::OltpService::new(core.clone());
        let ai = ai::AiService::new(core.clone(), catalog.iceberg.clone());
        let jobs = jobs::JobService::new(core.clone());
        let compute = compute::ComputeService::new(core.clone());
        let workflows =
            workflows::WorkflowService::new(core.clone(), serving.clone(), oltp.clone());
        let workspace_objects = wsobjects::WorkspaceObjectService::new(
            core.clone(),
            wsobjects::Delegates {
                jobs: jobs.clone(),
                workflows: workflows.clone(),
                compute: compute.clone(),
                oltp: oltp.clone(),
            },
        );
        let ops = platform::PlatformOps::new(core.clone());
        let sign_in = signin::SignInService::new(core.clone(), ops.billing.account.clone());
        Services {
            account: account::AccountService::new(core.clone()),
            platform: accounts::PlatformService::new(core.clone()),
            tenancy: tenancy::TenancyService::new(core.clone()),
            data_planes: tenancy::data_planes::DataPlaneService::new(core.clone()),
            deployment: tenancy::deployment::DeploymentService::new(core.clone()),
            metastores: metastores::MetastoreService::new(core.clone()),
            audit: audit::AuditService::new(core.clone()),
            system: system::SystemService::new(core.clone()),
            catalogs: catalog.catalogs,
            bindings: catalog.bindings,
            permissions: catalog.permissions,
            credentials: catalog.credentials,
            quality: quality::QualityService::new(core.clone(), catalog.iceberg.clone()),
            iceberg: catalog.iceberg,
            jobs,
            workspaces: workspaces::WorkspaceService::new(core.clone()),
            groups: groups::GroupService::new(core.clone()),
            workflows,
            serving,
            policies: catalog.policies,
            oltp,
            compute,
            scheduler: scheduler::SchedulerService::new(core.clone()),
            insights: insights::InsightsService::new(core.clone()),
            gateway: gateway::GatewayService::new(core.clone()),
            ai,
            ai_functions: ai_functions::AiFunctionService::new(core.clone()),
            objects: catalog.objects,
            metric_views: catalog.metric_views,
            identity: identity::IdentityService::new(core.clone()),
            workspace_objects,
            ops,
            sign_in,
            search: search::SearchService::new(core.clone()),
            dashboards: dashboards::DashboardService::new(core.clone()),
            qa_spaces: qa_spaces::QaSpaceService::new(core.clone()),
            bootstrap: bootstrap::BootstrapService::new(core),
        }
    }
}
