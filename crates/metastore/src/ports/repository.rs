//! Repository and Unit of Work ports. A unit of work is one transaction scoped
//! to one tenant: rows and the tuple operations derived from them commit
//! together or not at all (data_paths.grant_change).

use async_trait::async_trait;
use serde_json::Value;
use uuid::Uuid;

use crate::application::AppResult;
use crate::domain::{
    AclLevel, Catalog, Grant, Job, Metastore, Schema, SecurableKind, Table, Tenant, TupleOp,
};

#[async_trait]
pub trait UnitOfWorkFactory: Send + Sync {
    /// Begin a transaction bound to `tenant` for its whole life.
    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn UnitOfWork>>;
}

#[async_trait]
pub trait UnitOfWork: Send {
    fn catalogs(&mut self) -> &mut dyn CatalogRepository;
    fn tables(&mut self) -> &mut dyn TableRepository;
    fn grants(&mut self) -> &mut dyn GrantRepository;
    fn jobs(&mut self) -> &mut dyn JobRepository;
    fn outbox(&mut self) -> &mut dyn TupleOutbox;
    async fn commit(self: Box<Self>) -> AppResult<()>;
}

/// Metastores, catalogs and schemas (the containers).
#[async_trait]
pub trait CatalogRepository: Send {
    async fn ensure_account(&mut self, name: &str) -> AppResult<()>;
    async fn metastore(&mut self) -> AppResult<Option<Metastore>>;
    async fn insert_metastore(&mut self, m: &Metastore) -> AppResult<()>;
    /// Catalogs ordered by name, strictly after `after`.
    async fn list_catalogs(
        &mut self,
        metastore: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Catalog>>;
    async fn catalog_by_name(&mut self, metastore: Uuid, name: &str) -> AppResult<Option<Catalog>>;
    /// Fails with AlreadyExists on a duplicate name.
    async fn insert_catalog(&mut self, c: &Catalog) -> AppResult<()>;
    async fn list_schemas(
        &mut self,
        catalog: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Schema>>;
    async fn schema_by_name(&mut self, catalog: Uuid, name: &str) -> AppResult<Option<Schema>>;
    async fn insert_schema(&mut self, s: &Schema) -> AppResult<()>;
}

#[async_trait]
pub trait TableRepository: Send {
    /// Active tables ordered by name, strictly after `after`.
    async fn list_tables(
        &mut self,
        schema: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Table>>;
    async fn table_by_name(
        &mut self,
        schema: Uuid,
        name: &str,
        include_staged: bool,
    ) -> AppResult<Option<Table>>;
    async fn table_by_id(&mut self, id: Uuid) -> AppResult<Option<Table>>;
    async fn insert_table(&mut self, t: &Table) -> AppResult<()>;
    /// Move the metadata pointer from `expected_version` to a new file and
    /// mark the table active. Returns false when another commit won.
    async fn compare_and_swap(
        &mut self,
        id: Uuid,
        expected_version: i64,
        metadata_location: &str,
        metadata: &Value,
        updated_by: &str,
    ) -> AppResult<bool>;
    async fn delete_table(&mut self, id: Uuid) -> AppResult<()>;
}

/// Direct grants on securables; the source of truth for g_* tuples (P-SOT-02).
#[async_trait]
pub trait GrantRepository: Send {
    async fn list(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>>;
    /// Returns true when the grant is new.
    async fn add(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
        grant: &Grant,
        granted_by: &str,
    ) -> AppResult<bool>;
    /// Returns true when a grant was removed.
    async fn remove(&mut self, kind: SecurableKind, id: Uuid, grant: &Grant) -> AppResult<bool>;
    async fn remove_all(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>>;
}

#[async_trait]
pub trait JobRepository: Send {
    async fn insert(&mut self, job: &Job) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Job>>;
    async fn update(&mut self, job: &Job) -> AppResult<()>;
    async fn acl(&mut self, job: Uuid) -> AppResult<Vec<(String, AclLevel)>>;
    async fn acl_add(&mut self, job: Uuid, principal: &str, level: AclLevel) -> AppResult<bool>;
    async fn acl_remove(&mut self, job: Uuid, principal: &str, level: AclLevel) -> AppResult<bool>;
}

/// Ordered tuple operations recorded inside the unit of work.
#[async_trait]
pub trait TupleOutbox: Send {
    async fn enqueue(&mut self, ops: &[TupleOp]) -> AppResult<()>;
}
