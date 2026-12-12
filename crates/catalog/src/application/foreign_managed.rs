//! Foreign catalogs the platform registers itself (ADR-032 part 3,
//! AC-FED-01): every database instance's own database appears in the
//! catalog as a read-only foreign catalog, so the catalog is the one
//! governance layer for it too.
//!
//! - Created with the instance and dropped with it, in the same unit of
//!   work as the instance row; no API creates, drops, renames or rebinds
//!   one (`ensure_follows_instance`).
//! - Owned by the reserved principal `system`, like the system catalog
//!   (business-spec system_catalog), so nobody owns it by accident and its
//!   ownership never drifts from the instance's; mirrored schemas and tables
//!   are owned by `system` too (`foreign_listing`).
//! - ISOLATED and bound read-only to the instance's workspace only: the
//!   database is per workspace, so is its catalog.
//! - The instance's owner gets USE CATALOG, USE SCHEMA, SELECT and MANAGE on
//!   it - no more than IS_OWNER already reads through
//!   generateDatabaseCredential - so it can read through a warehouse and
//!   grant others; every grant is an ordinary catalog grant (OpenFGA).
//! - The data plane lists and reads the database with a short-lived read
//!   login it issues with its own admin login (P-BOUNDARY-01): no
//!   connection object and no secret in the control plane.

use std::collections::BTreeMap;

use lake_kernel::application::{AppError, AppResult, subjects};
use lake_kernel::domain::principal::SYSTEM_PRINCIPAL;
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Grant, RelationTuple, TupleOp};
use uuid::Uuid;

use super::foreign_listing::{ListingContext, all_schemas, drop_schema};
use crate::domain::foreign::{ForeignOrigin, ForeignSource};
use crate::domain::securable::Audit;
use crate::domain::{
    BindingType, Catalog, CatalogBinding, IsolationMode, Privilege, SecurableKind,
};
use crate::ports::{CatalogUnitOfWork, NewGrant};

/// Prefix of a database instance's catalog name.
pub const INSTANCE_CATALOG_PREFIX: &str = "oltp_";

/// What the instance owner holds on its instance's catalog.
pub const OWNER_PRIVILEGES: [Privilege; 4] = [
    Privilege::UseCatalog,
    Privilege::UseSchema,
    Privilege::Select,
    Privilege::Manage,
];

/// The database instance a catalog is registered for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceCatalog {
    pub instance_id: Uuid,
    pub instance_name: String,
    pub workspace_id: Uuid,
    /// The instance's Postgres database (`db_<id>`).
    pub database: String,
    /// The instance's owner, who gets OWNER_PRIVILEGES.
    pub owner: String,
}

/// Refuse a change a database instance's catalog takes only from its
/// instance: ownership, isolation and bindings.
pub fn ensure_follows_instance(c: &Catalog) -> AppResult<()> {
    if c.foreign
        .as_ref()
        .and_then(ForeignSource::instance_id)
        .is_some()
    {
        return Err(AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: catalog {} belongs to a database instance; its owner, isolation and bindings follow the instance, and it is dropped with it.",
            c.name
        )));
    }
    Ok(())
}

/// `oltp_<instance>`, or with the instance id's first 8 hex digits when a
/// catalog already has that name (instance names are unique per workspace,
/// catalog names per metastore).
async fn free_name(
    uow: &mut dyn CatalogUnitOfWork,
    metastore: Uuid,
    i: &InstanceCatalog,
) -> AppResult<String> {
    let base = format!("{INSTANCE_CATALOG_PREFIX}{}", i.instance_name);
    let suffixed = format!("{base}_{}", &i.instance_id.simple().to_string()[..8]);
    for name in [base, suffixed] {
        if uow
            .catalogs()
            .catalog_by_name(metastore, &name)
            .await?
            .is_none()
        {
            return Ok(name);
        }
    }
    Err(AppError::AlreadyExists(format!(
        "ALREADY_EXISTS: no free catalog name for database instance {}",
        i.instance_name
    )))
}

/// Register the instance's catalog (idempotent: an instance that has one
/// keeps it). Returns the catalog and the tuples to write; None when the
/// account has no metastore yet. The first listing is asked for by the
/// first listSchemas, once the database exists.
pub async fn register_instance_catalog(
    uow: &mut dyn CatalogUnitOfWork,
    i: &InstanceCatalog,
    ctx: &ListingContext<'_>,
) -> AppResult<Option<(Catalog, Vec<TupleOp>)>> {
    let Some(ms) = uow.catalogs().metastore().await? else {
        return Ok(None);
    };
    if uow
        .foreign()
        .catalog_of_instance(i.instance_id)
        .await?
        .is_some()
    {
        return Ok(None);
    }
    let id = ctx.ids.new_id();
    let catalog = Catalog {
        id,
        metastore_id: ms.id,
        name: free_name(uow, ms.id, i).await?,
        comment: Some(format!(
            "Database instance {}: a read-only mirror of its database, kept by the platform.",
            i.instance_name
        )),
        properties: BTreeMap::new(),
        storage_root: String::new(),
        isolation_mode: IsolationMode::Isolated,
        owner_subject: Some(user(SYSTEM_PRINCIPAL)),
        foreign: Some(ForeignSource {
            origin: ForeignOrigin::DatabaseInstance { id: i.instance_id },
            database: i.database.clone(),
        }),
        audit: Audit::new(SYSTEM_PRINCIPAL, ctx.now),
    };
    uow.catalogs().insert_catalog(&catalog).await?;
    let binding = CatalogBinding {
        workspace_id: i.workspace_id,
        binding_type: BindingType::ReadOnly,
    };
    uow.catalogs().put_binding(id, &binding).await?;
    let mut ops = vec![
        TupleOp::Write(RelationTuple::parent(
            AuthzKind::Catalog,
            id,
            AuthzKind::Metastore,
            ms.id,
        )),
        TupleOp::Write(RelationTuple::owner(
            SYSTEM_PRINCIPAL,
            AuthzKind::Catalog,
            id,
        )),
        TupleOp::Write(RelationTuple::isolated(id)),
        TupleOp::Write(RelationTuple::new(
            object(AuthzKind::Workspace, i.workspace_id),
            BindingType::ReadOnly.relation(),
            object(AuthzKind::Catalog, id),
        )),
    ];
    ops.extend(grant_owner(uow, id, &i.owner).await?);
    Ok(Some((catalog, ops)))
}

/// OWNER_PRIVILEGES on catalog `id` for the instance's owner.
async fn grant_owner(
    uow: &mut dyn CatalogUnitOfWork,
    id: Uuid,
    owner: &str,
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Catalog, id);
    let subject = subjects::subject(uow, owner).await?;
    let mut ops = Vec::new();
    for privilege in OWNER_PRIVILEGES {
        let grant = Grant {
            principal: owner.to_string(),
            privilege: privilege.name().to_string(),
        };
        let row = NewGrant {
            grant: &grant,
            subject: &subject,
            granted_by: SYSTEM_PRINCIPAL,
        };
        if uow.grants().add(SecurableKind::Catalog, id, row).await? {
            ops.push(TupleOp::Write(RelationTuple::new(
                subject.clone(),
                privilege.grant_relation(),
                on.clone(),
            )));
        }
    }
    Ok(ops)
}

/// Drop the instance's catalog, if it has one: its mirrored schemas and
/// tables with their grants, the catalog's grants and bindings, and every
/// tuple. Returns the tuples to delete.
pub async fn drop_instance_catalog(
    uow: &mut dyn CatalogUnitOfWork,
    instance: Uuid,
) -> AppResult<Vec<TupleOp>> {
    let Some(name) = uow.foreign().catalog_of_instance(instance).await? else {
        return Ok(vec![]);
    };
    let Some(ms) = uow.catalogs().metastore().await? else {
        return Ok(vec![]);
    };
    let Some(c) = uow.catalogs().catalog_by_name(ms.id, &name).await? else {
        return Ok(vec![]);
    };
    let mut ops = Vec::new();
    for s in all_schemas(uow, c.id).await?.into_values() {
        ops.extend(drop_schema(uow, &s).await?);
    }
    let on = object(AuthzKind::Catalog, c.id);
    for (gr, stored) in uow
        .grants()
        .remove_all(SecurableKind::Catalog, c.id)
        .await?
    {
        let Ok(privilege) = Privilege::parse(&gr.privilege) else {
            continue;
        };
        let subject = subjects::of_row(uow, &gr.principal, stored).await?;
        ops.push(TupleOp::Delete(RelationTuple::new(
            subject,
            privilege.grant_relation(),
            on.clone(),
        )));
    }
    for b in uow.catalogs().bindings(c.id).await? {
        uow.catalogs().remove_binding(c.id, b.workspace_id).await?;
        ops.push(TupleOp::Delete(RelationTuple::new(
            object(AuthzKind::Workspace, b.workspace_id),
            b.binding_type.relation(),
            on.clone(),
        )));
    }
    if c.isolation_mode == IsolationMode::Isolated {
        ops.push(TupleOp::Delete(RelationTuple::isolated(c.id)));
    }
    ops.push(TupleOp::Delete(RelationTuple::parent(
        AuthzKind::Catalog,
        c.id,
        AuthzKind::Metastore,
        c.metastore_id,
    )));
    let owner = c
        .owner_subject
        .clone()
        .unwrap_or_else(|| user(&c.audit.owner));
    ops.push(TupleOp::Delete(RelationTuple::new(owner, "owner", on)));
    uow.foreign().delete_catalog(c.id).await?;
    Ok(ops)
}
