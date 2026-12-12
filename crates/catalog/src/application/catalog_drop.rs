//! deleteCatalog, and the teardown of a catalog's tree it shares with the
//! drop of a database instance's catalog (foreign_managed) and with a
//! foreign listing that loses a schema (foreign_listing).
//!
//! - MANAGE on the catalog (x-authz). The system catalog and a database
//!   instance's catalog are refused with FAILED_PRECONDITION; the latter is
//!   dropped with its instance.
//! - A managed catalog with schemas needs `force`; force drops its schemas,
//!   their tables (staged ones too), volumes, functions and models, every
//!   grant on them and every tuple, in the same unit of work as the rows.
//! - A foreign catalog's schemas and tables are a cache of the remote
//!   database: it drops without force, and its listing state (pending
//!   requests included) goes with the row.
//! - No object in storage is deleted. Each managed prefix the catalog held
//!   is recorded as a storage orphan (domain::orphan) and returned.

use lake_kernel::application::{AppError, AppResult, subjects};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};
use uuid::Uuid;

use super::access::{self, Target};
use super::catalogs::CatalogService;
use super::iceberg::IcebergService;
use super::objects::drop_tuples;
use super::resolve;
use crate::domain::objects::{in_schema, is_object};
use crate::domain::orphan::outside_root;
use crate::domain::system::is_reserved_catalog_name;
use crate::domain::{
    AccessPath, Catalog, IsolationMode, LeftBehind, Privilege, Schema, SecurableKind,
    StorageOrphan, Table,
};
use crate::ports::{CatalogUnitOfWork, Scope};

/// Rows read per page while tearing down.
const PAGE: usize = 1000;

/// The audit reason recorded with what deleteCatalog leaves in storage.
pub const DELETE_REASON: &str = "deleteCatalog";

/// What a teardown removed and found: the tuples to delete and the managed
/// prefixes left in storage.
#[derive(Default)]
pub struct Teardown {
    pub ops: Vec<TupleOp>,
    pub left: Vec<LeftBehind>,
}

impl CatalogService {
    /// Drop catalog `name` (MANAGE). Returns the storage it left behind,
    /// as recorded.
    pub async fn delete_catalog(
        &self,
        p: &Principal,
        name: &str,
        force: bool,
    ) -> AppResult<Vec<StorageOrphan>> {
        let g = self.core.guard("deleteCatalog", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), name).await?;
        let target = Target::of(SecurableKind::Catalog, c.id);
        access::require(&g, AccessPath::Manage, target).await?;
        ensure_droppable(&c)?;
        let foreign = c.foreign.is_some();
        if !force && !foreign && !all_schemas(uow.as_mut(), c.id, 1).await?.is_empty() {
            return Err(AppError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: catalog {} is not empty; pass force=true to drop it with its schemas, tables, volumes, functions and models",
                c.name
            )));
        }
        let mut t = drop_catalog_tree(uow.as_mut(), &c).await?;
        let orphans = self.orphans(p, &c, std::mem::take(&mut t.left));
        uow.catalogs().record_orphans(&orphans).await?;
        uow.outbox().enqueue(&t.ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(orphans)
    }

    /// The managed prefixes worth recording: a managed catalog's root, and
    /// each child prefix outside it.
    fn orphans(&self, p: &Principal, c: &Catalog, left: Vec<LeftBehind>) -> Vec<StorageOrphan> {
        let mut keep = Vec::new();
        let root = if c.foreign.is_none() {
            self.core.layout.root_of(c)
        } else {
            String::new()
        };
        if !root.is_empty() {
            keep.push(LeftBehind {
                location: root.clone(),
                securable: SecurableKind::Catalog,
                securable_id: c.id,
                full_name: c.name.clone(),
            });
        }
        keep.extend(outside_root(&root, left));
        let now = self.core.now();
        keep.into_iter()
            .map(|l| StorageOrphan {
                id: self.core.new_id(),
                location: l.location,
                securable: l.securable,
                securable_id: l.securable_id,
                full_name: l.full_name,
                reason: DELETE_REASON.to_string(),
                recorded_at: now,
                recorded_by: p.name.clone(),
            })
            .collect()
    }
}

/// The system catalog and a database instance's catalog are never dropped
/// by deleteCatalog.
fn ensure_droppable(c: &Catalog) -> AppResult<()> {
    if is_reserved_catalog_name(&c.name) {
        // business-spec system_catalog: read-only for every caller.
        return Err(AppError::PermissionDenied(
            crate::domain::system::READ_ONLY.into(),
        ));
    }
    let instance = c.foreign.as_ref().and_then(|f| f.instance_id());
    if instance.is_some() {
        return Err(AppError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: catalog {} belongs to a database instance; it is dropped with its instance",
            c.name
        )));
    }
    Ok(())
}

/// Up to `limit` schemas of a catalog (every one for `usize::MAX`).
pub(super) async fn all_schemas(
    uow: &mut dyn CatalogUnitOfWork,
    catalog: Uuid,
    limit: usize,
) -> AppResult<Vec<Schema>> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    while out.len() < limit {
        let n = PAGE.min(limit - out.len());
        let batch = uow
            .catalogs()
            .list_schemas(catalog, after.as_deref(), n)
            .await?;
        let done = batch.len() < n;
        after = batch.last().map(|s| s.name.clone());
        out.extend(batch);
        if done {
            break;
        }
    }
    Ok(out)
}

/// Every table of a schema, staged ones included.
async fn all_tables(uow: &mut dyn CatalogUnitOfWork, schema: Uuid) -> AppResult<Vec<Table>> {
    let mut out = uow.tables().staged_tables(schema).await?;
    let mut after: Option<String> = None;
    loop {
        let batch = uow
            .tables()
            .list_tables(schema, after.as_deref(), PAGE)
            .await?;
        let done = batch.len() < PAGE;
        after = batch.last().map(|t| t.name.clone());
        out.extend(batch);
        if done {
            return Ok(out);
        }
    }
}

/// Remove a schema with everything in it: its tables, its volumes,
/// functions and models, their grants and tuples, then its own grants,
/// tuples and row.
pub(super) async fn drop_schema(
    uow: &mut dyn CatalogUnitOfWork,
    s: &Schema,
) -> AppResult<Teardown> {
    let mut t = Teardown::default();
    for table in all_tables(uow, s.id).await? {
        t.left.extend(LeftBehind::of_table(&table));
        t.ops.extend(IcebergService::drop_in(uow, &table).await?);
    }
    for kind in SecurableKind::ALL {
        if !(is_object(kind) && in_schema(kind)) {
            continue;
        }
        loop {
            let batch = uow
                .objects()
                .list_objects(kind, Scope::Schema(s.id), None, PAGE)
                .await?;
            let done = batch.len() < PAGE;
            for o in &batch {
                t.left.extend(LeftBehind::of_object(o));
                t.ops.extend(drop_tuples(uow, o).await?);
                uow.objects().delete_object(o.id).await?;
            }
            if done {
                break;
            }
        }
    }
    let on = object(AuthzKind::Schema, s.id);
    t.ops
        .extend(grant_deletes(uow, SecurableKind::Schema, s.id, &on).await?);
    t.ops.push(TupleOp::Delete(RelationTuple::parent(
        AuthzKind::Schema,
        s.id,
        AuthzKind::Catalog,
        s.catalog_id,
    )));
    t.ops.push(TupleOp::Delete(RelationTuple::owner(
        &s.audit.owner,
        AuthzKind::Schema,
        s.id,
    )));
    uow.catalogs().delete_schema(s.id).await?;
    Ok(t)
}

/// Remove a catalog's tree: its schemas (drop_schema), its grants,
/// bindings, isolation, parent and owner tuples, then its row. No guard and
/// no commit: the caller's unit of work commits the rows with the returned
/// tuple operations.
pub async fn drop_catalog_tree(
    uow: &mut dyn CatalogUnitOfWork,
    c: &Catalog,
) -> AppResult<Teardown> {
    let mut t = Teardown::default();
    for s in all_schemas(uow, c.id, usize::MAX).await? {
        let child = drop_schema(uow, &s).await?;
        t.ops.extend(child.ops);
        t.left.extend(child.left);
    }
    let on = object(AuthzKind::Catalog, c.id);
    t.ops
        .extend(grant_deletes(uow, SecurableKind::Catalog, c.id, &on).await?);
    for b in uow.catalogs().bindings(c.id).await? {
        uow.catalogs().remove_binding(c.id, b.workspace_id).await?;
        t.ops.push(TupleOp::Delete(RelationTuple::new(
            object(AuthzKind::Workspace, b.workspace_id),
            b.binding_type.relation(),
            on.clone(),
        )));
    }
    if c.isolation_mode == IsolationMode::Isolated {
        t.ops.push(TupleOp::Delete(RelationTuple::isolated(c.id)));
    }
    t.ops.push(TupleOp::Delete(RelationTuple::parent(
        AuthzKind::Catalog,
        c.id,
        AuthzKind::Metastore,
        c.metastore_id,
    )));
    let owner = c
        .owner_subject
        .clone()
        .unwrap_or_else(|| user(&c.audit.owner));
    t.ops
        .push(TupleOp::Delete(RelationTuple::new(owner, "owner", on)));
    uow.catalogs().delete_catalog(c.id).await?;
    Ok(t)
}

/// Remove every direct grant on a securable; returns the tuples to delete
/// (each grant's stored subject).
async fn grant_deletes(
    uow: &mut dyn CatalogUnitOfWork,
    kind: SecurableKind,
    id: Uuid,
    on: &str,
) -> AppResult<Vec<TupleOp>> {
    let mut ops = Vec::new();
    for (gr, stored) in uow.grants().remove_all(kind, id).await? {
        let Ok(privilege) = Privilege::parse(&gr.privilege) else {
            continue;
        };
        let subject = subjects::of_row(uow, &gr.principal, stored).await?;
        ops.push(TupleOp::Delete(RelationTuple::new(
            subject,
            privilege.grant_relation(),
            on.to_string(),
        )));
    }
    Ok(ops)
}
