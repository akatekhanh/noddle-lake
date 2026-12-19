//! Catalog repositories and the catalog's unit of work: the kernel unit of
//! work plus the catalog's tables. Rows and the tuple operations derived
//! from them commit together or not at all (data_paths.grant_change).

use async_trait::async_trait;
use lake_kernel::application::AppResult;
use lake_kernel::domain::{Grant, Tenant};
use lake_kernel::ports::{StoredSubject, UnitOfWork};
use serde_json::Value;
use uuid::Uuid;

use crate::domain::{
    BindingType, Catalog, CatalogBinding, Metastore, Policy, Schema, SecurableKind, StorageOrphan,
    Table, TablePolicies,
};

/// Begins catalog units of work.
#[async_trait]
pub trait CatalogUnitOfWorkFactory: Send + Sync {
    /// Begin a transaction bound to `tenant` for its whole life.
    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn CatalogUnitOfWork>>;
}

/// One tenant-scoped transaction over the catalog's repositories.
pub trait CatalogUnitOfWork: UnitOfWork {
    /// Metastores, catalogs, schemas and bindings.
    fn catalogs(&mut self) -> &mut dyn CatalogRepository;
    /// Tables and their metadata pointers.
    fn tables(&mut self) -> &mut dyn TableRepository;
    /// Direct grants on securables.
    fn grants(&mut self) -> &mut dyn GrantRepository;
    /// Row filters and column masks.
    fn policies(&mut self) -> &mut dyn PolicyRepository;
    /// The phase-9 securables (volumes, functions, models, credentials,
    /// external locations, connections).
    fn objects(&mut self) -> &mut dyn super::ObjectRepository;
    /// Foreign catalogs' listing state (ADR-032).
    fn foreign(&mut self) -> &mut dyn super::ForeignRepository;
    /// Metric view definitions (phase 15).
    fn metric_views(&mut self) -> &mut dyn super::MetricViewRepository;
}

/// Metastores, catalogs and schemas (the containers).
#[async_trait]
pub trait CatalogRepository: Send {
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
    /// Persist a catalog's mutable fields (comment, properties, owner,
    /// isolation mode, updated_*).
    async fn update_catalog(&mut self, c: &Catalog) -> AppResult<()>;
    /// Workspaces the catalog is bound to, ordered by workspace id.
    async fn bindings(&mut self, catalog: Uuid) -> AppResult<Vec<CatalogBinding>>;
    /// Insert or change a binding; returns the type it had before, if any.
    async fn put_binding(
        &mut self,
        catalog: Uuid,
        binding: &CatalogBinding,
    ) -> AppResult<Option<BindingType>>;
    /// Remove a binding; returns the type it had, if any.
    async fn remove_binding(
        &mut self,
        catalog: Uuid,
        workspace: Uuid,
    ) -> AppResult<Option<BindingType>>;
    /// Remove a schema row (its tables and objects are removed first).
    async fn delete_schema(&mut self, schema: Uuid) -> AppResult<()>;
    /// Remove a catalog row (its schemas are removed first); its bindings
    /// and a foreign catalog's listing state go with it.
    async fn delete_catalog(&mut self, catalog: Uuid) -> AppResult<()>;
    /// Record managed storage a drop left behind (domain::orphan).
    async fn record_orphans(&mut self, orphans: &[StorageOrphan]) -> AppResult<()>;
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
    async fn compare_and_swap(&mut self, swap: &PointerSwap<'_>) -> AppResult<bool>;
    async fn delete_table(&mut self, id: Uuid) -> AppResult<()>;
    /// Staged tables of a schema (stage-creates never committed), which no
    /// listing shows.
    async fn staged_tables(&mut self, schema: Uuid) -> AppResult<Vec<Table>>;
}

/// One compare-and-swap of a table's metadata pointer.
#[derive(Clone, Copy, Debug)]
pub struct PointerSwap<'a> {
    pub table_id: Uuid,
    pub expected_version: i64,
    pub metadata_location: &'a str,
    pub metadata: &'a Value,
    pub updated_by: &'a str,
    /// The table comment when the commit changed the Iceberg `comment`
    /// property (Some(None) clears it); None leaves it as it is.
    pub comment: Option<Option<&'a str>>,
}

/// A grant row to record, with the subject its tuple is written with.
#[derive(Clone, Copy, Debug)]
pub struct NewGrant<'a> {
    pub grant: &'a Grant,
    pub subject: &'a str,
    pub granted_by: &'a str,
}

/// Direct grants on securables; the source of truth for g_* tuples (P-SOT-02).
#[async_trait]
pub trait GrantRepository: Send {
    async fn list(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>>;
    /// Returns true when the grant is new.
    async fn add(&mut self, kind: SecurableKind, id: Uuid, row: NewGrant<'_>) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such grant.
    async fn remove(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
        grant: &Grant,
    ) -> AppResult<Option<StoredSubject>>;
    async fn remove_all(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
    ) -> AppResult<Vec<(Grant, StoredSubject)>>;
}

/// Row filters and column masks of tables (business-spec policies).
#[async_trait]
pub trait PolicyRepository: Send {
    /// The table's policies; empty when it has none.
    async fn table_policies(&mut self, table: Uuid) -> AppResult<TablePolicies>;
    /// Insert or replace the table's row filter.
    async fn put_row_filter(&mut self, table: Uuid, policy: &Policy) -> AppResult<()>;
    /// Returns true when a row filter was removed.
    async fn delete_row_filter(&mut self, table: Uuid) -> AppResult<bool>;
    /// Insert or replace the mask of one column.
    async fn put_column_mask(
        &mut self,
        table: Uuid,
        column: &str,
        policy: &Policy,
    ) -> AppResult<()>;
    /// Returns true when a mask was removed.
    async fn delete_column_mask(&mut self, table: Uuid, column: &str) -> AppResult<bool>;
}
