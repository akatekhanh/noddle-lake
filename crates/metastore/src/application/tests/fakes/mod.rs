//! In-memory fakes of every port, for fast service tests with no stack.

mod account_admins;
mod ai;
mod compute;
mod daily;
mod foreign;
mod identity;
mod more;
mod objects;
mod oltp;
mod platform;
mod policies;
mod ports;
mod repos;
mod system;
mod tenancy;
mod workflows;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use uuid::Uuid;

use crate::application::{Deps, PlatformPorts, Services, Settings, TenancyPorts, TenancySettings};
use crate::domain::{AclLevel, Group, Job, Mart, Workspace};
use crate::ports::{
    GroupRepository, JobRepository, MartRepository, OltpRepository, UnitOfWork, UnitOfWorkFactory,
    WorkspaceRepository,
};
pub use compute::MemFleet;
pub use daily::MemOltpFleet;
use lake_catalog::domain::{
    Catalog, CatalogBinding, Metastore, Policy, Schema, SecurableKind, Table,
};
use lake_catalog::ports::{
    CatalogRepository, CatalogUnitOfWork, GrantRepository, PolicyRepository, TableRepository,
};
use lake_kernel::application::AppResult;
use lake_kernel::domain::{AdminLevel, Grant, Tenant, TupleOp};
use lake_kernel::ports::{
    Clock, GroupDirectory, PrincipalRepository, TupleOutbox, WorkspaceDirectory,
};
pub use platform::MemPlatform;
pub use ports::{
    Call, FakeAgents, FakeTokens, FakeVendor, FixedClock, MemFiles, MemQueue, NoopRelay,
    RecordingAuthorizer, SeqIds,
};
pub use system::{MemAudit, MemSystem};
pub use tenancy::MemTenancy;
pub use workflows::{MemWorkflowSchedule, UtcOnly};

#[derive(Clone, Default)]
pub struct Mem {
    pub metastore: Option<Metastore>,
    pub catalogs: Vec<Catalog>,
    pub schemas: Vec<Schema>,
    pub tables: Vec<Table>,
    /// (kind, id, grant, stored subject)
    pub grants: Vec<(SecurableKind, Uuid, Grant, String)>,
    pub jobs: Vec<Job>,
    /// (job, principal, level, stored subject)
    pub acl: Vec<(Uuid, String, AclLevel, String)>,
    pub outbox: Vec<TupleOp>,
    pub workspaces: Vec<Workspace>,
    /// (workspace, principal, role, stored subject)
    pub members: Vec<(Uuid, String, AdminLevel, String)>,
    pub groups: Vec<Group>,
    pub marts: Vec<Mart>,
    pub bindings: Vec<(Uuid, CatalogBinding)>,
    pub row_filters: Vec<(Uuid, Policy)>,
    pub masks: Vec<(Uuid, String, Policy)>,
    pub principals: Vec<(Uuid, String)>,
    pub instances: Vec<crate::domain::DatabaseInstance>,
    pub synced: Vec<crate::domain::SyncedTable>,
    pub feeds: Vec<crate::domain::ChangeFeed>,
    /// (instance, principal, level, stored subject)
    pub instance_acl: Vec<(Uuid, String, crate::domain::InstanceLevel, String)>,
    pub cleanups: Vec<crate::domain::OltpCleanup>,
    /// Audit events in recording order (cursor = position + 1).
    pub audit: Vec<crate::domain::AuditEvent>,
    /// (system table, export cursor, last exported at)
    pub system_exports: Vec<(String, i64, chrono::DateTime<Utc>)>,
    /// Computes, their ACL rows, job placements and timelines.
    pub compute: compute::Computes,
    /// Metastore rows described by provisioning or updateMetastore.
    pub metastore_records: Vec<crate::domain::MetastoreRecord>,
    /// Workflows, their ACL rows, schedules and runs.
    pub workflows: workflows::Workflows,
    /// Query history and database backups (migration 0012).
    pub daily: daily::Daily,
    /// Phase-9 securables, model versions and identities (0015, 0016).
    pub phase9: objects::Phase9,
    /// Serving endpoints, vector search and feature tables (0017).
    pub ai: ai::Ai,
    /// Managed storage drops left behind (0030).
    pub orphans: Vec<lake_catalog::domain::StorageOrphan>,
}

pub struct MemUowFactory(pub Arc<Mutex<Mem>>);

#[async_trait]
impl UnitOfWorkFactory for MemUowFactory {
    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn UnitOfWork>> {
        let work = self.0.lock().unwrap().clone();
        Ok(Box::new(MemUow {
            shared: self.0.clone(),
            work,
            tenant,
        }))
    }
}

/// Snapshot isolation: works on a copy, publishes it on commit.
pub struct MemUow {
    shared: Arc<Mutex<Mem>>,
    work: Mem,
    /// The tenant the unit of work is bound to (computes are scoped by it).
    tenant: Tenant,
}

#[async_trait]
impl lake_kernel::ports::UnitOfWork for MemUow {
    fn outbox(&mut self) -> &mut dyn TupleOutbox {
        self
    }
    fn directory(&mut self) -> &mut dyn GroupDirectory {
        self
    }
    fn principals(&mut self) -> &mut dyn PrincipalRepository {
        self
    }
    fn tenancy(&mut self) -> &mut dyn WorkspaceDirectory {
        self
    }
    async fn commit(self: Box<Self>) -> AppResult<()> {
        *self.shared.lock().unwrap() = self.work;
        Ok(())
    }
}

impl CatalogUnitOfWork for MemUow {
    fn catalogs(&mut self) -> &mut dyn CatalogRepository {
        self
    }
    fn tables(&mut self) -> &mut dyn TableRepository {
        self
    }
    fn grants(&mut self) -> &mut dyn GrantRepository {
        self
    }
    fn policies(&mut self) -> &mut dyn PolicyRepository {
        self
    }
    fn objects(&mut self) -> &mut dyn lake_catalog::ports::ObjectRepository {
        self
    }
    fn foreign(&mut self) -> &mut dyn lake_catalog::ports::ForeignRepository {
        self
    }
}

impl UnitOfWork for MemUow {
    fn jobs(&mut self) -> &mut dyn JobRepository {
        self
    }
    fn workspaces(&mut self) -> &mut dyn WorkspaceRepository {
        self
    }
    fn groups(&mut self) -> &mut dyn GroupRepository {
        self
    }
    fn marts(&mut self) -> &mut dyn MartRepository {
        self
    }
    fn oltp(&mut self) -> &mut dyn OltpRepository {
        self
    }
    fn computes(&mut self) -> &mut dyn crate::ports::ComputeRepository {
        self
    }
    fn metastores(&mut self) -> &mut dyn crate::ports::MetastoreRepository {
        self
    }
    fn workflows(&mut self) -> &mut dyn crate::ports::WorkflowRepository {
        self
    }
    fn query_history(&mut self) -> &mut dyn crate::ports::QueryHistoryRepository {
        self
    }
    fn oltp_daily(&mut self) -> &mut dyn crate::ports::OltpDailyRepository {
        self
    }
    fn identity(&mut self) -> &mut dyn crate::ports::IdentityRepository {
        self
    }
    fn workspace_objects(&mut self) -> &mut dyn crate::ports::WorkspaceObjectRepository {
        self
    }
    fn ai(&mut self) -> &mut dyn crate::ports::AiRepository {
        self
    }
    fn account_admins(&mut self) -> &mut dyn crate::ports::AccountAdminRepository {
        self
    }
}

#[async_trait]
impl TupleOutbox for MemUow {
    async fn enqueue(&mut self, ops: &[TupleOp]) -> AppResult<()> {
        self.work.outbox.extend_from_slice(ops);
        Ok(())
    }
}

pub struct Harness {
    pub services: Services,
    pub authz: Arc<RecordingAuthorizer>,
    pub mem: Arc<Mutex<Mem>>,
    pub clock: Arc<FixedClock>,
    pub agents: Arc<FakeAgents>,
    pub tenancy: Arc<MemTenancy>,
}

/// The dev account (the bootstrap one) and the managed plane with the
/// fakes' agent names.
fn seed_tenancy(t: &MemTenancy, now: chrono::DateTime<Utc>) {
    use crate::domain::data_plane::managed_plane_id;
    use crate::domain::{
        Account, AccountStatus, DataPlane, PlaneAgent, PlaneKind, Product, Quotas,
    };
    let dev = Tenant::dev();
    let mut reg = t.reg.lock().unwrap();
    reg.accounts.push((
        Account {
            id: dev.account_id,
            name: "dev".into(),
            display_name: None,
            status: AccountStatus::Active,
            suspended_at: None,
            mode: crate::domain::DeploymentMode::Saas,
            region: None,
            first_admin: Some("admin".into()),
            quotas: Quotas::BOOTSTRAP,
            products: Product::ALL.to_vec(),
            engines: vec![],
            fga_store: Some("store-dev".into()),
            default_workspace_id: Some(dev.workspace_id),
            created_at: now,
            deployment: None,
        },
        None,
    ));
    reg.planes.push(DataPlane {
        id: managed_plane_id(),
        account_id: None,
        name: "managed".into(),
        kind: PlaneKind::Managed,
        urls: crate::domain::data_plane::PlaneUrls::default(),
        agents: ["agent-a", "agent-b", "a"]
            .iter()
            .map(|i| PlaneAgent {
                identity: (*i).into(),
                added_at: now,
                revoked_at: None,
            })
            .collect(),
    });
}

pub fn harness() -> Harness {
    let mem = Arc::new(Mutex::new(Mem::default()));
    let authz = Arc::new(RecordingAuthorizer::default());
    let clock = Arc::new(FixedClock(Mutex::new(Utc::now())));
    let agents = Arc::new(FakeAgents::default());
    let tenancy = Arc::new(MemTenancy::new(mem.clone()));
    seed_tenancy(&tenancy, clock.now());
    let services = Services::new(deps(
        &mem,
        authz.clone(),
        clock.clone(),
        agents.clone(),
        &tenancy,
    ));
    Harness {
        services,
        authz,
        mem,
        clock,
        agents,
        tenancy,
    }
}

/// The services' ports over the in-memory fakes.
fn deps(
    mem: &Arc<Mutex<Mem>>,
    authz: Arc<RecordingAuthorizer>,
    clock: Arc<FixedClock>,
    agents: Arc<FakeAgents>,
    tenancy: &Arc<MemTenancy>,
) -> Deps {
    Deps {
        uow: Arc::new(MemUowFactory(mem.clone())),
        relay: Arc::new(NoopRelay),
        authorizer: authz,
        vendor: Arc::new(FakeVendor),
        metadata: Arc::new(MemFiles::default()),
        queue: Arc::new(MemQueue::new(mem.clone())),
        tokens: Arc::new(FakeTokens),
        clock,
        ids: Arc::new(SeqIds(Mutex::new(0))),
        agents,
        audit: Arc::new(MemAudit(mem.clone())),
        compute: Arc::new(MemFleet(mem.clone())),
        oltp_fleet: Arc::new(MemOltpFleet(mem.clone())),
        workflow_schedule: Arc::new(MemWorkflowSchedule(mem.clone())),
        ai_fleet: Arc::new(ai::MemAiFleet(mem.clone())),
        secret_tombstones: Arc::new(identity::MemTombstones(mem.clone())),
        foreign_sync: Arc::new(foreign::MemForeignQueue),
        zones: Arc::new(UtcOnly),
        system: Arc::new(MemSystem(mem.clone())),
        tenancy: TenancyPorts {
            accounts: tenancy.clone(),
            planes: tenancy.clone(),
            stores: tenancy.clone(),
        },
        platform: platform_ports(),
        settings: test_settings(),
    }
}

fn platform_ports() -> PlatformPorts {
    let ops = Arc::new(platform::MemPlatform::default());
    PlatformPorts {
        usage: ops.clone(),
        staff: ops.clone(),
        fleet: ops,
        purge: None,
        billing: super::billing::billing_ports(),
    }
}

fn test_settings() -> Settings {
    Settings {
        bucket: "lake".into(),
        list_scan_budget: 3,
        fresh_window_secs: 10,
        gateway_url: "http://gateway.invalid".into(),
        ai_gateway_url: "http://ai-gateway.invalid".into(),
        lease_secs: 30,
        job_token_ttl_secs: 600,
        deployment_mode: crate::domain::DeploymentMode::Saas,
        system_export_interval_secs: 0,
        audit_retention_days: 90,
        public_url: "http://lake.invalid".into(),
        tenancy: TenancySettings {
            platform_admins: vec!["root".into()],
            bootstrap: Tenant::dev(),
            hosts_hybrid: true,
            version: "0.0.0-test".into(),
            staff: Default::default(),
        },
    }
}
