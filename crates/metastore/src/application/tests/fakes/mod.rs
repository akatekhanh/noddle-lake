//! In-memory fakes of every port, for fast service tests with no stack.

mod more;
mod oltp;
mod policies;
mod ports;
mod repos;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use uuid::Uuid;

use crate::application::{AppResult, Deps, Services, Settings};
use crate::domain::{
    AclLevel, AdminLevel, Catalog, CatalogBinding, Grant, Group, Job, Mart, Metastore, Policy,
    Schema, SecurableKind, Table, Tenant, TupleOp, Workspace,
};
use crate::ports::*;
pub use ports::{
    Call, FakeTokens, FakeVendor, FixedClock, MemFiles, MemQueue, NoopRelay, RecordingAuthorizer,
    SeqIds,
};

#[derive(Clone, Default)]
pub struct Mem {
    pub metastore: Option<Metastore>,
    pub catalogs: Vec<Catalog>,
    pub schemas: Vec<Schema>,
    pub tables: Vec<Table>,
    pub grants: Vec<(SecurableKind, Uuid, Grant)>,
    pub jobs: Vec<Job>,
    pub acl: Vec<(Uuid, String, AclLevel)>,
    pub outbox: Vec<TupleOp>,
    pub workspaces: Vec<Workspace>,
    pub members: Vec<(Uuid, String, AdminLevel)>,
    pub groups: Vec<Group>,
    pub marts: Vec<Mart>,
    pub bindings: Vec<(Uuid, CatalogBinding)>,
    pub row_filters: Vec<(Uuid, Policy)>,
    pub masks: Vec<(Uuid, String, Policy)>,
    pub principals: Vec<(Uuid, String)>,
    pub instances: Vec<crate::domain::DatabaseInstance>,
    pub synced: Vec<crate::domain::SyncedTable>,
    pub feeds: Vec<crate::domain::ChangeFeed>,
    pub instance_acl: Vec<(Uuid, String, crate::domain::InstanceLevel)>,
}

pub struct MemUowFactory(pub Arc<Mutex<Mem>>);

#[async_trait]
impl UnitOfWorkFactory for MemUowFactory {
    async fn begin(&self, _tenant: Tenant) -> AppResult<Box<dyn UnitOfWork>> {
        let work = self.0.lock().unwrap().clone();
        Ok(Box::new(MemUow {
            shared: self.0.clone(),
            work,
        }))
    }
}

/// Snapshot isolation: works on a copy, publishes it on commit.
pub struct MemUow {
    shared: Arc<Mutex<Mem>>,
    work: Mem,
}

#[async_trait]
impl UnitOfWork for MemUow {
    fn catalogs(&mut self) -> &mut dyn CatalogRepository {
        self
    }
    fn tables(&mut self) -> &mut dyn TableRepository {
        self
    }
    fn grants(&mut self) -> &mut dyn GrantRepository {
        self
    }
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
    fn policies(&mut self) -> &mut dyn PolicyRepository {
        self
    }
    fn principals(&mut self) -> &mut dyn PrincipalRepository {
        self
    }
    fn oltp(&mut self) -> &mut dyn OltpRepository {
        self
    }
    fn outbox(&mut self) -> &mut dyn TupleOutbox {
        self
    }
    async fn commit(self: Box<Self>) -> AppResult<()> {
        *self.shared.lock().unwrap() = self.work;
        Ok(())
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
}

pub fn harness() -> Harness {
    let mem = Arc::new(Mutex::new(Mem::default()));
    let authz = Arc::new(RecordingAuthorizer::default());
    let clock = Arc::new(FixedClock(Mutex::new(Utc::now())));
    let services = Services::new(Deps {
        uow: Arc::new(MemUowFactory(mem.clone())),
        relay: Arc::new(NoopRelay),
        authorizer: authz.clone(),
        vendor: Arc::new(FakeVendor),
        metadata: Arc::new(MemFiles::default()),
        queue: Arc::new(MemQueue::new(mem.clone())),
        tokens: Arc::new(FakeTokens),
        clock: clock.clone(),
        ids: Arc::new(SeqIds(Mutex::new(0))),
        settings: Settings {
            bucket: "lake".into(),
            list_scan_budget: 3,
            fresh_window_secs: 10,
            gateway_url: "http://gateway.invalid".into(),
            lease_secs: 30,
            job_token_ttl_secs: 600,
        },
    });
    Harness {
        services,
        authz,
        mem,
        clock,
    }
}
