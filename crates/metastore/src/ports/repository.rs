//! Repository and Unit of Work ports. A unit of work is one transaction scoped
//! to one tenant: rows and the tuple operations derived from them commit
//! together or not at all (data_paths.grant_change).

use async_trait::async_trait;
use serde_json::Value;
use uuid::Uuid;

use crate::application::AppResult;
use crate::domain::{
    AclLevel, AdminLevel, BindingType, Catalog, CatalogBinding, Grant, Group, Job, JobQuery, Mart,
    MembershipDiff, Metastore, Policy, Schema, SecurableKind, Table, TablePolicies, Tenant,
    TupleOp, Workspace,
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
    fn workspaces(&mut self) -> &mut dyn WorkspaceRepository;
    fn groups(&mut self) -> &mut dyn GroupRepository;
    fn marts(&mut self) -> &mut dyn MartRepository;
    fn policies(&mut self) -> &mut dyn PolicyRepository;
    fn principals(&mut self) -> &mut dyn PrincipalRepository;
    fn oltp(&mut self) -> &mut dyn super::OltpRepository;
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
}

/// One compare-and-swap of a table's metadata pointer.
#[derive(Clone, Copy, Debug)]
pub struct PointerSwap<'a> {
    pub table_id: Uuid,
    pub expected_version: i64,
    pub metadata_location: &'a str,
    pub metadata: &'a Value,
    pub updated_by: &'a str,
}

/// The tuple subject stored with a grant, ACL or member row (migration
/// 0007): `user:<id>` or `group:<id>#member`, exactly as its tuple was
/// written. None only for a row written before 0007 that the startup
/// backfill has not reached yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSubject(pub Option<String>);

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

#[async_trait]
pub trait JobRepository: Send {
    async fn insert(&mut self, job: &Job) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Job>>;
    /// Jobs of `workspace` in listing order (created_at, id descending),
    /// strictly after `q.after`, at most `q.limit`.
    async fn list(&mut self, workspace: Uuid, q: &JobQuery) -> AppResult<Vec<Job>>;
    async fn update(&mut self, job: &Job) -> AppResult<()>;
    async fn acl(&mut self, job: Uuid) -> AppResult<Vec<(String, AclLevel)>>;
    /// Returns true when the row is new; `subject` is its tuple's subject.
    async fn acl_add(
        &mut self,
        job: Uuid,
        principal: &str,
        level: AclLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn acl_remove(
        &mut self,
        job: Uuid,
        principal: &str,
        level: AclLevel,
    ) -> AppResult<Option<StoredSubject>>;
}

/// Workspaces of the account and their members (admin_scopes.workspace).
#[async_trait]
pub trait WorkspaceRepository: Send {
    /// Fails with AlreadyExists on a duplicate name.
    async fn insert(&mut self, workspace: &Workspace) -> AppResult<()>;
    async fn by_id(&mut self, id: Uuid) -> AppResult<Option<Workspace>>;
    async fn by_name(&mut self, name: &str) -> AppResult<Option<Workspace>>;
    /// Workspaces ordered by name, strictly after `after`.
    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Workspace>>;
    /// (principal, role) rows, ordered by principal.
    async fn members(&mut self, workspace: Uuid) -> AppResult<Vec<(String, AdminLevel)>>;
    /// Returns true when the row is new; `subject` is its tuple's subject.
    async fn add_member(
        &mut self,
        workspace: Uuid,
        principal: &str,
        role: AdminLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn remove_member(
        &mut self,
        workspace: Uuid,
        principal: &str,
        role: AdminLevel,
    ) -> AppResult<Option<StoredSubject>>;
}

/// Account-level groups, the membership source of truth (identity.membership_ssot).
#[async_trait]
pub trait GroupRepository: Send {
    /// Groups ordered by display name; `name` narrows to an exact display name.
    async fn list(&mut self, name: Option<&str>) -> AppResult<Vec<Group>>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Group>>;
    /// The id of the group with this display name, if one exists.
    async fn id_by_name(&mut self, name: &str) -> AppResult<Option<Uuid>>;
    /// Fails with AlreadyExists on a duplicate display name.
    async fn insert(&mut self, group: &Group) -> AppResult<()>;
    /// Persist the display name and apply a membership difference.
    async fn save(&mut self, group: &Group, diff: &MembershipDiff) -> AppResult<()>;
    async fn delete(&mut self, id: Uuid) -> AppResult<()>;
    /// Whether `principal` is a direct or nested member of group `group`.
    async fn is_member(&mut self, principal: &str, group: Uuid) -> AppResult<bool>;
    /// Whether `name` holds a grant, an ACL level, a workspace role or an
    /// ownership as a user: in the account, and among the calling
    /// workspace's jobs and database instances.
    async fn held_by_user(&mut self, name: &str) -> AppResult<bool>;
}

/// Serving marts of the calling workspace.
#[async_trait]
pub trait MartRepository: Send {
    /// Fails with AlreadyExists on a duplicate name in the workspace.
    async fn insert(&mut self, mart: &Mart) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Mart>>;
    /// Marts ordered by name, strictly after `after`.
    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Mart>>;
    async fn update(&mut self, mart: &Mart) -> AppResult<()>;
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

/// Principal names by id: the directory a data token's subject (an id) is
/// read from, so current_user() never comes from a token.
#[async_trait]
pub trait PrincipalRepository: Send {
    /// Remember that `id` names `name` (idempotent).
    async fn record(&mut self, id: Uuid, name: &str) -> AppResult<()>;
    /// The name of principal `id`, if the account has seen it.
    async fn name_of(&mut self, id: Uuid) -> AppResult<Option<String>>;
}

/// Ordered tuple operations recorded inside the unit of work.
#[async_trait]
pub trait TupleOutbox: Send {
    async fn enqueue(&mut self, ops: &[TupleOp]) -> AppResult<()>;
}
