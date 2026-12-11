//! In-memory fakes of every port, for fast service tests with no stack.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::application::{AppError, AppResult, Deps, Services, Settings};
use crate::domain::{
    AclLevel, Catalog, Grant, Job, Metastore, RelationTuple, Schema, SecurableKind, Table, Tenant,
    TupleOp,
};
use crate::ports::*;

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
    fn outbox(&mut self) -> &mut dyn TupleOutbox {
        self
    }
    async fn commit(self: Box<Self>) -> AppResult<()> {
        *self.shared.lock().unwrap() = self.work;
        Ok(())
    }
}

fn page<T: Clone>(
    items: impl Iterator<Item = T>,
    name: impl Fn(&T) -> String,
    after: Option<&str>,
    limit: usize,
) -> Vec<T> {
    let mut v: Vec<T> = items
        .filter(|i| after.is_none_or(|a| name(i).as_str() > a))
        .collect();
    v.sort_by_key(|i| name(i));
    v.truncate(limit);
    v
}

fn dup() -> AppError {
    AppError::AlreadyExists("duplicate".into())
}

#[async_trait]
impl CatalogRepository for MemUow {
    async fn ensure_account(&mut self, _name: &str) -> AppResult<()> {
        Ok(())
    }
    async fn metastore(&mut self) -> AppResult<Option<Metastore>> {
        Ok(self.work.metastore.clone())
    }
    async fn insert_metastore(&mut self, m: &Metastore) -> AppResult<()> {
        self.work.metastore = Some(m.clone());
        Ok(())
    }
    async fn list_catalogs(
        &mut self,
        ms: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Catalog>> {
        Ok(page(
            self.work
                .catalogs
                .iter()
                .filter(|c| c.metastore_id == ms)
                .cloned(),
            |c| c.name.clone(),
            after,
            limit,
        ))
    }
    async fn catalog_by_name(&mut self, ms: Uuid, name: &str) -> AppResult<Option<Catalog>> {
        Ok(self
            .work
            .catalogs
            .iter()
            .find(|c| c.metastore_id == ms && c.name == name)
            .cloned())
    }
    async fn insert_catalog(&mut self, c: &Catalog) -> AppResult<()> {
        if self.work.catalogs.iter().any(|x| x.name == c.name) {
            return Err(dup());
        }
        self.work.catalogs.push(c.clone());
        Ok(())
    }
    async fn list_schemas(
        &mut self,
        catalog: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Schema>> {
        Ok(page(
            self.work
                .schemas
                .iter()
                .filter(|s| s.catalog_id == catalog)
                .cloned(),
            |s| s.name.clone(),
            after,
            limit,
        ))
    }
    async fn schema_by_name(&mut self, catalog: Uuid, name: &str) -> AppResult<Option<Schema>> {
        Ok(self
            .work
            .schemas
            .iter()
            .find(|s| s.catalog_id == catalog && s.name == name)
            .cloned())
    }
    async fn insert_schema(&mut self, s: &Schema) -> AppResult<()> {
        if self
            .work
            .schemas
            .iter()
            .any(|x| x.catalog_id == s.catalog_id && x.name == s.name)
        {
            return Err(dup());
        }
        self.work.schemas.push(s.clone());
        Ok(())
    }
}

#[async_trait]
impl TableRepository for MemUow {
    async fn list_tables(
        &mut self,
        schema: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Table>> {
        let active = self
            .work
            .tables
            .iter()
            .filter(|t| t.schema_id == schema && t.state == crate::domain::TableState::Active);
        Ok(page(active.cloned(), |t| t.name.clone(), after, limit))
    }
    async fn table_by_name(
        &mut self,
        schema: Uuid,
        name: &str,
        staged: bool,
    ) -> AppResult<Option<Table>> {
        Ok(self
            .work
            .tables
            .iter()
            .find(|t| {
                t.schema_id == schema
                    && t.name == name
                    && (staged || t.state == crate::domain::TableState::Active)
            })
            .cloned())
    }
    async fn table_by_id(&mut self, id: Uuid) -> AppResult<Option<Table>> {
        Ok(self.work.tables.iter().find(|t| t.id == id).cloned())
    }
    async fn insert_table(&mut self, t: &Table) -> AppResult<()> {
        if self
            .work
            .tables
            .iter()
            .any(|x| x.schema_id == t.schema_id && x.name == t.name)
        {
            return Err(dup());
        }
        self.work.tables.push(t.clone());
        Ok(())
    }
    async fn compare_and_swap(
        &mut self,
        id: Uuid,
        v: i64,
        loc: &str,
        md: &Value,
        _by: &str,
    ) -> AppResult<bool> {
        match self
            .work
            .tables
            .iter_mut()
            .find(|t| t.id == id && t.version == v)
        {
            Some(t) => {
                t.metadata_location = Some(loc.to_string());
                t.metadata = Some(md.clone());
                t.version += 1;
                t.state = crate::domain::TableState::Active;
                Ok(true)
            }
            None => Ok(false),
        }
    }
    async fn delete_table(&mut self, id: Uuid) -> AppResult<()> {
        self.work.tables.retain(|t| t.id != id);
        Ok(())
    }
}

#[async_trait]
impl GrantRepository for MemUow {
    async fn list(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>> {
        Ok(self
            .work
            .grants
            .iter()
            .filter(|(k, i, _)| *k == kind && *i == id)
            .map(|(_, _, g)| g.clone())
            .collect())
    }
    async fn add(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
        g: &Grant,
        _by: &str,
    ) -> AppResult<bool> {
        if self
            .work
            .grants
            .iter()
            .any(|(k, i, x)| *k == kind && *i == id && x == g)
        {
            return Ok(false);
        }
        self.work.grants.push((kind, id, g.clone()));
        Ok(true)
    }
    async fn remove(&mut self, kind: SecurableKind, id: Uuid, g: &Grant) -> AppResult<bool> {
        let before = self.work.grants.len();
        self.work
            .grants
            .retain(|(k, i, x)| !(*k == kind && *i == id && x == g));
        Ok(self.work.grants.len() != before)
    }
    async fn remove_all(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>> {
        let gone = self.list(kind, id).await?;
        self.work
            .grants
            .retain(|(k, i, _)| !(*k == kind && *i == id));
        Ok(gone)
    }
}

#[async_trait]
impl JobRepository for MemUow {
    async fn insert(&mut self, j: &Job) -> AppResult<()> {
        self.work.jobs.push(j.clone());
        Ok(())
    }
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Job>> {
        Ok(self.work.jobs.iter().find(|j| j.id == id).cloned())
    }
    async fn update(&mut self, j: &Job) -> AppResult<()> {
        if let Some(x) = self.work.jobs.iter_mut().find(|x| x.id == j.id) {
            *x = j.clone();
        }
        Ok(())
    }
    async fn acl(&mut self, job: Uuid) -> AppResult<Vec<(String, AclLevel)>> {
        Ok(self
            .work
            .acl
            .iter()
            .filter(|(j, _, _)| *j == job)
            .map(|(_, p, l)| (p.clone(), *l))
            .collect())
    }
    async fn acl_add(&mut self, job: Uuid, p: &str, l: AclLevel) -> AppResult<bool> {
        if self
            .work
            .acl
            .iter()
            .any(|(j, x, y)| *j == job && x == p && *y == l)
        {
            return Ok(false);
        }
        self.work.acl.push((job, p.to_string(), l));
        Ok(true)
    }
    async fn acl_remove(&mut self, job: Uuid, p: &str, l: AclLevel) -> AppResult<bool> {
        let before = self.work.acl.len();
        self.work
            .acl
            .retain(|(j, x, y)| !(*j == job && x == p && *y == l));
        Ok(before != self.work.acl.len())
    }
}

#[async_trait]
impl TupleOutbox for MemUow {
    async fn enqueue(&mut self, ops: &[TupleOp]) -> AppResult<()> {
        self.work.outbox.extend_from_slice(ops);
        Ok(())
    }
}

/// One authorization call as the fake saw it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Call {
    pub filter: bool,
    pub object_type: String,
    pub relation: String,
}

/// Records every call; allows everything unless a relation is denied.
#[derive(Default)]
pub struct RecordingAuthorizer {
    pub calls: Mutex<Vec<Call>>,
    pub denied: Mutex<Vec<String>>,
    pub consistency: Mutex<Vec<Consistency>>,
}

impl RecordingAuthorizer {
    fn record(&self, t: &RelationTuple, filter: bool, c: Consistency) -> bool {
        let object_type = t.object.split(':').next().unwrap_or_default().to_string();
        self.calls.lock().unwrap().push(Call {
            filter,
            object_type,
            relation: t.relation.clone(),
        });
        self.consistency.lock().unwrap().push(c);
        !self.denied.lock().unwrap().contains(&t.relation)
    }
    pub fn take(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

#[async_trait]
impl Authorizer for RecordingAuthorizer {
    async fn check(&self, t: &RelationTuple, c: Consistency) -> AppResult<bool> {
        Ok(self.record(t, false, c))
    }
    async fn batch_check(&self, ts: &[RelationTuple], c: Consistency) -> AppResult<Vec<bool>> {
        Ok(ts.iter().map(|t| self.record(t, true, c)).collect())
    }
    fn has_relation(&self, object_type: &str, relation: &str) -> bool {
        // The fake reads the same model file the real authorizer serves.
        let model: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../authz/model.json"
        )))
        .unwrap();
        model["type_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|td| td["type"] == object_type && td["relations"].get(relation).is_some())
    }
}

pub struct NoopRelay;

#[async_trait]
impl OutboxRelay for NoopRelay {
    async fn flush(&self, _account: Uuid) -> AppResult<()> {
        Ok(())
    }
}

pub struct FakeVendor;

#[async_trait]
impl CredentialVendor for FakeVendor {
    async fn vend(&self, r: &CredentialRequest) -> AppResult<VendedCredential> {
        Ok(VendedCredential {
            access_key_id: format!("AK-{:?}", r.access),
            secret_access_key: "secret".into(),
            session_token: "token".into(),
            expires_at: Utc::now() + Duration::minutes(60),
            endpoint: "http://storage.invalid".into(),
            region: "us-east-1".into(),
            path_style: true,
        })
    }
}

#[derive(Default)]
pub struct MemFiles(pub Mutex<HashMap<String, Vec<u8>>>);

#[async_trait]
impl MetadataStore for MemFiles {
    async fn write(&self, location: &str, body: Vec<u8>) -> AppResult<()> {
        self.0.lock().unwrap().insert(location.to_string(), body);
        Ok(())
    }
    async fn read(&self, location: &str) -> AppResult<Vec<u8>> {
        self.0
            .lock()
            .unwrap()
            .get(location)
            .cloned()
            .ok_or_else(|| AppError::internal("missing"))
    }
}

pub struct FixedClock(pub Mutex<DateTime<Utc>>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

pub struct SeqIds(pub Mutex<u128>);

impl IdGenerator for SeqIds {
    fn new_id(&self) -> Uuid {
        let mut n = self.0.lock().unwrap();
        *n += 1;
        Uuid::from_u128(*n)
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
        clock: clock.clone(),
        ids: Arc::new(SeqIds(Mutex::new(0))),
        settings: Settings {
            bucket: "lake".into(),
            list_scan_budget: 3,
            fresh_window_secs: 10,
        },
    });
    Harness {
        services,
        authz,
        mem,
        clock,
    }
}
