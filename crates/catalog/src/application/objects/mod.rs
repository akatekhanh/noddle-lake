//! The phase-9 securables on the UC surface (AC-UC-01): volumes,
//! functions, registered models (versions and aliases in `models`),
//! storage credentials, external locations, connections and service
//! credentials. Every access goes through catalog_access; each type's
//! operations are named in OPS.

mod create;
mod models;
pub mod specs;

use create::location_url;
pub use models::NewVersion;
pub use specs::{NewObject, ObjectUpdate, SpecRequest};

use std::sync::Arc;

use lake_kernel::application::{
    AppError, AppResult, Guard, Missing, PageCursor, PageRequest, subjects,
};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Principal, PrincipalName, RelationTuple, TupleOp};

use super::access::{self, Target};
use super::{Core, resolve};
use crate::domain::objects::{in_schema, is_object, object_name};
use crate::domain::securable::Audit;
use crate::domain::{
    AccessPath, Catalog, ObjectSpec, SecurableKind, TableFullName, UcObject, descriptor,
};
use crate::ports::{CatalogUnitOfWork, Scope};

/// Largest page of any object listing.
pub const MAX_OBJECTS: usize = 1000;

/// The operations of one type: list, create, get, update, delete.
#[derive(Clone, Copy, Debug)]
pub struct Ops {
    pub list: &'static str,
    pub create: &'static str,
    pub get: &'static str,
    pub update: &'static str,
    pub delete: &'static str,
}

const fn ops(
    list: &'static str,
    create: &'static str,
    get: &'static str,
    update: &'static str,
    delete: &'static str,
) -> Ops {
    Ops {
        list,
        create,
        get,
        update,
        delete,
    }
}

/// The operations of each phase-9 type (openapi operationIds).
pub fn ops_of(kind: SecurableKind) -> AppResult<Ops> {
    Ok(match kind {
        SecurableKind::Volume => ops(
            "listVolumes",
            "createVolume",
            "getVolume",
            "updateVolume",
            "deleteVolume",
        ),
        SecurableKind::Function => ops(
            "listFunctions",
            "createFunction",
            "getFunction",
            "updateFunction",
            "deleteFunction",
        ),
        SecurableKind::RegisteredModel => ops(
            "listRegisteredModels",
            "createRegisteredModel",
            "getRegisteredModel",
            "updateRegisteredModel",
            "deleteRegisteredModel",
        ),
        SecurableKind::StorageCredential => ops(
            "listStorageCredentials",
            "createStorageCredential",
            "getStorageCredential",
            "updateStorageCredential",
            "deleteStorageCredential",
        ),
        SecurableKind::ExternalLocation => ops(
            "listExternalLocations",
            "createExternalLocation",
            "getExternalLocation",
            "updateExternalLocation",
            "deleteExternalLocation",
        ),
        SecurableKind::Connection => ops(
            "listConnections",
            "createConnection",
            "getConnection",
            "updateConnection",
            "deleteConnection",
        ),
        SecurableKind::ServiceCredential => ops(
            "listServiceCredentials",
            "createServiceCredential",
            "getServiceCredential",
            "updateServiceCredential",
            "deleteServiceCredential",
        ),
        other => {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: {} has no object operations",
                other.as_str()
            )));
        }
    })
}

/// NOT_FOUND for an object of `kind`.
pub fn missing(kind: SecurableKind, name: &str) -> AppError {
    AppError::not_found(Missing::Object(kind.as_str()), name)
}

fn authz_of(kind: SecurableKind) -> AppResult<AuthzKind> {
    descriptor(kind)
        .authz_type
        .ok_or_else(|| AppError::internal(format!("{} is not served", kind.as_str())))
}

/// An object resolved by type and (full) name, with its catalog when it
/// lives in a schema.
pub async fn resolve_object(
    uow: &mut dyn CatalogUnitOfWork,
    kind: SecurableKind,
    full_name: &str,
) -> AppResult<(UcObject, Option<Catalog>)> {
    if !in_schema(kind) {
        let ms = resolve::metastore(uow).await?;
        let name = object_name(full_name)?;
        let o = uow
            .objects()
            .object_by_name(kind, Scope::Metastore(ms.id), &name)
            .await?
            .ok_or_else(|| missing(kind, full_name))?;
        return Ok((o, None));
    }
    let n = TableFullName::parse(full_name)?;
    let (c, s) = resolve::schema(uow, n.catalog.as_str(), n.schema.as_str()).await?;
    let o = uow
        .objects()
        .object_by_name(kind, Scope::Schema(s.id), n.table.as_str())
        .await?
        .ok_or_else(|| missing(kind, full_name))?;
    Ok((o, Some(c)))
}

#[derive(Clone)]
pub struct ObjectService {
    pub(in crate::application) core: Arc<Core>,
}

impl ObjectService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        ObjectService { core }
    }

    /// Objects of `kind` the caller may see (READ METADATA, or a privilege
    /// that reads them); schema types need the schema's names.
    pub async fn list(
        &self,
        p: &Principal,
        kind: SecurableKind,
        (catalog, schema): (Option<&str>, Option<&str>),
        page: PageRequest,
    ) -> AppResult<(Vec<UcObject>, Option<String>)> {
        let g = self.core.guard(ops_of(kind)?.list, p).await?;
        self.list_in(&g, kind, (catalog, schema), page).await
    }

    /// list* after the guard.
    pub(in crate::application) async fn list_in(
        &self,
        g: &Guard<'_>,
        kind: SecurableKind,
        (catalog, schema): (Option<&str>, Option<&str>),
        page: PageRequest,
    ) -> AppResult<(Vec<UcObject>, Option<String>)> {
        let mut uow = self.core.begin(g.principal().tenant).await?;
        // Models list across catalogs; volumes and functions need a schema.
        let spans = kind == SecurableKind::RegisteredModel;
        let scope = match (in_schema(kind), catalog, schema) {
            (true, Some(c), Some(s)) => {
                Scope::Schema(resolve::schema(uow.as_mut(), c, s).await?.1.id)
            }
            (true, None, Some(_)) => {
                return Err(AppError::invalid(
                    "INVALID_PARAMETER_VALUE: schema_name needs catalog_name",
                ));
            }
            (true, Some(c), None) if spans => {
                Scope::Catalog(resolve::catalog(uow.as_mut(), c).await?.id)
            }
            (true, None, None) if spans => {
                Scope::Schemas(resolve::metastore(uow.as_mut()).await?.id)
            }
            (true, _, _) => {
                return Err(AppError::invalid(
                    "INVALID_PARAMETER_VALUE: catalog_name and schema_name are required",
                ));
            }
            (false, _, _) => Scope::Metastore(resolve::metastore(uow.as_mut()).await?.id),
        };
        let key = |o: &UcObject| {
            if scope.spans_schemas() {
                o.full_name()
            } else {
                o.name.clone()
            }
        };
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_OBJECTS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow
                .objects()
                .list_objects(kind, scope, cur.after(), n)
                .await?;
            let ids: Vec<_> = batch.iter().map(|o| o.id).collect();
            let ok = access::visible(g, AccessPath::BrowseMetadata, kind, &ids).await?;
            cur.absorb(batch, ok, n, key);
        }
        Ok(cur.finish())
    }

    /// One object; NOT_FOUND when the caller may not read its metadata
    /// (PERMISSION_DENIED from a workspace its isolated catalog is not
    /// bound to, as getTable).
    pub async fn get(&self, p: &Principal, kind: SecurableKind, name: &str) -> AppResult<UcObject> {
        let g = self.core.guard(ops_of(kind)?.get, p).await?;
        self.get_in(&g, kind, name).await
    }

    /// get* after the guard.
    pub(in crate::application) async fn get_in(
        &self,
        g: &Guard<'_>,
        kind: SecurableKind,
        name: &str,
    ) -> AppResult<UcObject> {
        let mut uow = self.core.begin(g.principal().tenant).await?;
        let (o, catalog) = resolve_object(uow.as_mut(), kind, name).await?;
        if !access::permits(g, AccessPath::BrowseMetadata, Target::of(kind, o.id)).await? {
            let hidden = missing(kind, name);
            return Err(match &catalog {
                Some(c) => {
                    super::catalogs::unbrowsable(uow.as_mut(), g.principal(), c, hidden).await?
                }
                None => hidden,
            });
        }
        Ok(o)
    }

    /// Create one object under its schema or the metastore; the creator owns it.
    pub async fn create(&self, p: &Principal, req: NewObject) -> AppResult<UcObject> {
        let kind = req.spec.kind();
        let g = self.core.guard(ops_of(kind)?.create, p).await?;
        let name = object_name(&req.name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (parent, parent_target, root) = self.parent(uow.as_mut(), p, kind, &req).await?;
        access::require(&g, AccessPath::Create(kind), parent_target).await?;
        let id = self.core.new_id();
        let spec = self
            .spec(&g, uow.as_mut(), (kind, id, &parent, &root), &req.spec)
            .await?;
        let o = UcObject {
            id,
            parent,
            name,
            comment: req.comment,
            owner_subject: user(&p.name),
            spec,
            audit: Audit::new(&p.name, self.core.now()),
        };
        uow.objects().insert_object(&o).await?;
        let authz = authz_of(kind)?;
        let parent_tuple =
            RelationTuple::parent(authz, id, authz_of(parent_target.kind)?, parent_target.id);
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(parent_tuple),
                TupleOp::Write(RelationTuple::owner(&p.name, authz, id)),
            ])
            .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(o)
    }

    /// Rename, comment, transfer ownership or change the type's settings (MANAGE).
    pub async fn update(
        &self,
        p: &Principal,
        kind: SecurableKind,
        name: &str,
        req: ObjectUpdate,
    ) -> AppResult<UcObject> {
        let g = self.core.guard(ops_of(kind)?.update, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (mut o, catalog) = resolve_object(uow.as_mut(), kind, name).await?;
        if let Some(c) = &catalog {
            super::system::ensure_writable(&c.name, p)?;
        }
        access::require(&g, AccessPath::Manage, Target::of(kind, o.id)).await?;
        specs::apply_update(&mut o.spec, &req)?;
        if let (Some(url), ObjectSpec::ExternalLocation { url: current, .. }) =
            (&req.url, &mut o.spec)
        {
            let roots = self.core.layout.managed_roots();
            *current = location_url(uow.as_mut(), &roots, url, Some(o.id)).await?;
        }
        if let Some(new_name) = &req.new_name {
            o.name = object_name(new_name)?;
        }
        if let Some(comment) = req.comment {
            o.comment = Some(comment);
        }
        let mut ops = Vec::new();
        if let Some(owner) = req.owner.as_deref() {
            ops.extend(transfer_owner(uow.as_mut(), &mut o, owner).await?);
        }
        o.audit.updated_at = Some(self.core.now());
        o.audit.updated_by = Some(p.name.clone());
        uow.objects().update_object(&o).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(o)
    }

    /// Drop an object, its grants and its tuples (MANAGE). A storage
    /// credential still used by an external location needs `force`; a
    /// connection foreign catalogs still read through is refused, with or
    /// without it.
    pub async fn delete(
        &self,
        p: &Principal,
        kind: SecurableKind,
        name: &str,
        force: bool,
    ) -> AppResult<()> {
        let g = self.core.guard(ops_of(kind)?.delete, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (o, catalog) = resolve_object(uow.as_mut(), kind, name).await?;
        if let Some(c) = &catalog {
            super::system::ensure_writable(&c.name, p)?;
        }
        access::require(&g, AccessPath::Manage, Target::of(kind, o.id)).await?;
        if kind == SecurableKind::StorageCredential && !force {
            let users = uow.objects().locations_using(o.id).await?;
            if !users.is_empty() {
                return Err(AppError::FailedPrecondition(format!(
                    "FAILED_PRECONDITION: external locations {} use this credential; pass force=true",
                    users.join(", ")
                )));
            }
        }
        if kind == SecurableKind::Connection {
            // openapi deleteConnection: force does not apply here.
            let users = uow.foreign().catalogs_using(o.id).await?;
            if !users.is_empty() {
                return Err(AppError::FailedPrecondition(format!(
                    "FAILED_PRECONDITION: foreign catalogs {} read through connection {}; drop those catalogs first",
                    users.join(", "),
                    o.name
                )));
            }
        }
        let ops = drop_tuples(uow.as_mut(), &o).await?;
        uow.objects().delete_object(o.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }
}

/// Move the owner tuple from the stored subject to the new owner's.
async fn transfer_owner(
    uow: &mut dyn CatalogUnitOfWork,
    o: &mut UcObject,
    owner: &str,
) -> AppResult<Vec<TupleOp>> {
    let owner = PrincipalName::parse(owner)?.into_string();
    if owner == o.audit.owner {
        return Ok(vec![]);
    }
    let on = object(authz_of(o.kind())?, o.id);
    let new = subjects::subject(uow, &owner).await?;
    let old = std::mem::replace(&mut o.owner_subject, new.clone());
    o.audit.owner = owner;
    Ok(vec![
        TupleOp::Delete(RelationTuple::new(old, "owner", on.clone())),
        TupleOp::Write(RelationTuple::new(new, "owner", on)),
    ])
}

/// Every tuple of a dropped object: grants, owner and parent link.
pub(super) async fn drop_tuples(
    uow: &mut dyn CatalogUnitOfWork,
    o: &UcObject,
) -> AppResult<Vec<TupleOp>> {
    let kind = o.kind();
    let authz = authz_of(kind)?;
    let on = object(authz, o.id);
    let mut ops = Vec::new();
    for (grant, stored) in uow.grants().remove_all(kind, o.id).await? {
        let privilege = crate::domain::Privilege::parse(&grant.privilege)?;
        let subject = subjects::of_row(uow, &grant.principal, stored).await?;
        ops.push(TupleOp::Delete(RelationTuple::new(
            subject,
            privilege.grant_relation(),
            on.clone(),
        )));
    }
    ops.push(TupleOp::Delete(RelationTuple::new(
        o.owner_subject.clone(),
        "owner",
        on.clone(),
    )));
    let (parent_kind, parent_id) = match o.parent.schema_id {
        Some(schema) => (AuthzKind::Schema, schema),
        None => (AuthzKind::Metastore, o.parent.metastore_id),
    };
    ops.push(TupleOp::Delete(RelationTuple::parent(
        authz,
        o.id,
        parent_kind,
        parent_id,
    )));
    Ok(ops)
}

/// Whether `kind` is served by this service.
pub fn serves(kind: SecurableKind) -> bool {
    is_object(kind)
}
