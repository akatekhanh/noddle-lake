//! Catalog administration that drives workspace isolation (business-spec
//! workspace_binding): isolation mode, owner transfer, comment and the
//! catalog's workspace bindings. Each change commits its rows and tuples
//! together (data_paths.grant_change).

use std::collections::BTreeMap;
use std::sync::Arc;

use uuid::Uuid;

use lake_kernel::application::{AppError, AppResult, Missing, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, PrincipalName, RelationTuple, TupleOp};

use super::access::{self, Target};
use super::{Core, resolve};
use crate::domain::{
    AccessPath, BindingType, Catalog, CatalogBinding, IsolationMode, SecurableKind,
};
use crate::ports::CatalogUnitOfWork;

/// updateCatalog: every field optional; absent means unchanged.
#[derive(Clone, Debug, Default)]
pub struct UpdateCatalog {
    pub new_name: Option<String>,
    pub comment: Option<String>,
    pub owner: Option<String>,
    pub isolation_mode: Option<String>,
    pub properties: Option<BTreeMap<String, String>>,
}

/// updateBindings: bindings to add (or change) and workspaces to unbind.
#[derive(Clone, Debug, Default)]
pub struct UpdateBindings {
    pub add: Vec<(String, String)>,
    pub remove: Vec<String>,
}

#[derive(Clone)]
pub struct BindingService {
    core: Arc<Core>,
}

impl BindingService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        BindingService { core }
    }

    pub async fn update_catalog(
        &self,
        p: &Principal,
        name: &str,
        req: UpdateCatalog,
    ) -> AppResult<Catalog> {
        let g = self.core.guard("updateCatalog", p).await?;
        super::system::ensure_writable(name, p)?;
        if req.new_name.as_deref().is_some_and(|n| n != name) {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: renaming a catalog is not supported yet",
            ));
        }
        let mode = req
            .isolation_mode
            .as_deref()
            .map(IsolationMode::parse)
            .transpose()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut c = resolve::catalog(uow.as_mut(), name).await?;
        access::require(
            &g,
            AccessPath::Manage,
            Target::of(SecurableKind::Catalog, c.id),
        )
        .await?;
        if req.owner.is_some() || mode.is_some() {
            super::foreign_managed::ensure_follows_instance(&c)?;
        }
        let mut ops = Vec::new();
        if let Some(owner) = req.owner.as_deref() {
            ops.extend(transfer_owner(uow.as_mut(), &mut c, owner).await?);
        }
        if let Some(mode) = mode {
            ops.extend(set_isolation(uow.as_mut(), &mut c, mode, p.tenant.workspace_id).await?);
        }
        if let Some(comment) = req.comment {
            c.comment = Some(comment);
        }
        if let Some(properties) = req.properties {
            c.properties = properties;
        }
        c.audit.updated_at = Some(self.core.now());
        c.audit.updated_by = Some(p.name.clone());
        uow.catalogs().update_catalog(&c).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(c)
    }

    pub async fn get(
        &self,
        p: &Principal,
        securable_type: &str,
        name: &str,
    ) -> AppResult<Vec<CatalogBinding>> {
        let g = self.core.guard("getBindings", p).await?;
        only_catalogs(securable_type)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), name).await?;
        let target = Target::of(SecurableKind::Catalog, c.id);
        if !access::permits(&g, AccessPath::BrowseMetadata, target).await? {
            return Err(AppError::not_found(Missing::Catalog, name));
        }
        uow.catalogs().bindings(c.id).await
    }

    pub async fn update(
        &self,
        p: &Principal,
        securable_type: &str,
        name: &str,
        req: UpdateBindings,
    ) -> AppResult<Vec<CatalogBinding>> {
        let g = self.core.guard("updateBindings", p).await?;
        only_catalogs(securable_type)?;
        super::system::ensure_writable(name, p)?;
        let (add, remove) = parse_bindings(&req)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), name).await?;
        access::require(
            &g,
            AccessPath::Manage,
            Target::of(SecurableKind::Catalog, c.id),
        )
        .await?;
        super::foreign_managed::ensure_follows_instance(&c)?;
        let mut ops = Vec::new();
        for ws in remove {
            ops.extend(unbind(uow.as_mut(), c.id, ws).await?);
        }
        for b in add {
            ops.extend(bind(uow.as_mut(), c.id, b).await?);
        }
        uow.outbox().enqueue(&ops).await?;
        let bindings = uow.catalogs().bindings(c.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(bindings)
    }
}

fn only_catalogs(securable_type: &str) -> AppResult<()> {
    if securable_type.eq_ignore_ascii_case("catalog") {
        return Ok(());
    }
    Err(AppError::invalid(format!(
        "INVALID_PARAMETER_VALUE: bindings on {securable_type} are not served yet (catalog only)"
    )))
}

fn workspace_id(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw)
        .map_err(|_| AppError::invalid("INVALID_PARAMETER_VALUE: workspace_id must be a UUID"))
}

fn parse_bindings(req: &UpdateBindings) -> AppResult<(Vec<CatalogBinding>, Vec<Uuid>)> {
    let mut add = Vec::with_capacity(req.add.len());
    for (ws, kind) in &req.add {
        add.push(CatalogBinding {
            workspace_id: workspace_id(ws)?,
            binding_type: BindingType::parse(kind)?,
        });
    }
    let remove = req
        .remove
        .iter()
        .map(|ws| workspace_id(ws))
        .collect::<AppResult<Vec<_>>>()?;
    Ok((add, remove))
}

fn binding_tuple(catalog: Uuid, workspace: Uuid, kind: BindingType) -> RelationTuple {
    RelationTuple::new(
        object(AuthzKind::Workspace, workspace),
        kind.relation(),
        object(AuthzKind::Catalog, catalog),
    )
}

async fn bind(
    uow: &mut dyn CatalogUnitOfWork,
    catalog: Uuid,
    binding: CatalogBinding,
) -> AppResult<Vec<TupleOp>> {
    if !uow.tenancy().workspace_exists(binding.workspace_id).await? {
        return Err(AppError::not_found(
            Missing::Workspace,
            binding.workspace_id,
        ));
    }
    let before = uow.catalogs().put_binding(catalog, &binding).await?;
    let mut ops = Vec::new();
    if let Some(old) = before.filter(|old| *old != binding.binding_type) {
        ops.push(TupleOp::Delete(binding_tuple(
            catalog,
            binding.workspace_id,
            old,
        )));
    }
    if before != Some(binding.binding_type) {
        ops.push(TupleOp::Write(binding_tuple(
            catalog,
            binding.workspace_id,
            binding.binding_type,
        )));
    }
    Ok(ops)
}

async fn unbind(
    uow: &mut dyn CatalogUnitOfWork,
    catalog: Uuid,
    workspace: Uuid,
) -> AppResult<Vec<TupleOp>> {
    Ok(
        match uow.catalogs().remove_binding(catalog, workspace).await? {
            Some(old) => vec![TupleOp::Delete(binding_tuple(catalog, workspace, old))],
            None => vec![],
        },
    )
}

/// ownership_rules: the owner tuple moves in the same commit as the row.
/// The old tuple is the one stored with the catalog (its subject), so a
/// group created since under the old owner's name cannot keep it alive.
async fn transfer_owner(
    uow: &mut dyn CatalogUnitOfWork,
    c: &mut Catalog,
    owner: &str,
) -> AppResult<Vec<TupleOp>> {
    let owner = PrincipalName::parse(owner)?.into_string();
    if owner == c.audit.owner {
        return Ok(vec![]);
    }
    let on = object(AuthzKind::Catalog, c.id);
    let old = match c.owner_subject.take() {
        Some(subject) => subject,
        None => subjects::subject(uow, &c.audit.owner).await?,
    };
    let new = subjects::subject(uow, &owner).await?;
    c.audit.owner = owner;
    c.owner_subject = Some(new.clone());
    Ok(vec![
        TupleOp::Delete(RelationTuple::new(old, "owner", on.clone())),
        TupleOp::Write(RelationTuple::new(new, "owner", on)),
    ])
}

/// Switching to ISOLATED binds the calling workspace read_write when the
/// catalog has no bindings yet, so the switch never locks its caller out.
async fn set_isolation(
    uow: &mut dyn CatalogUnitOfWork,
    c: &mut Catalog,
    mode: IsolationMode,
    calling_workspace: Uuid,
) -> AppResult<Vec<TupleOp>> {
    if mode == c.isolation_mode {
        return Ok(vec![]);
    }
    c.isolation_mode = mode;
    let marker = RelationTuple::isolated(c.id);
    if mode == IsolationMode::Open {
        return Ok(vec![TupleOp::Delete(marker)]);
    }
    let mut ops = vec![TupleOp::Write(marker)];
    if uow.catalogs().bindings(c.id).await?.is_empty() {
        let own = CatalogBinding {
            workspace_id: calling_workspace,
            binding_type: BindingType::ReadWrite,
        };
        ops.extend(bind(uow, c.id, own).await?);
    }
    Ok(ops)
}
