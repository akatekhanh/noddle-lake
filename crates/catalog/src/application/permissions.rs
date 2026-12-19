//! Grants on securables (flows.grant, data_paths.grant_change).

mod effective;

pub use effective::{EffectivePermissions, serves_effective};

use std::sync::Arc;

use uuid::Uuid;

use lake_kernel::application::{AppError, AppResult, Guard, Missing, Question, subjects};
use lake_kernel::domain::acl::assignments;
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AuthzKind, Grant, Name, PermissionsChange, Principal, PrivilegeAssignment, RelationTuple,
    TupleOp,
};
use lake_kernel::ports::Authorizer;

use super::access::{self, Target};
use super::{Core, resolve};
use crate::domain::system;
use crate::domain::{
    AccessPath, Catalog, Privilege, SchemaFullName, SecurableKind, TableFullName, descriptor,
    privilege_change,
};
use crate::ports::{CatalogUnitOfWork, NewGrant};

/// One requested change as it arrives (privileges still unparsed).
#[derive(Clone, Debug, Default)]
pub struct RawChange {
    pub principal: String,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

/// A securable resolved to its authorization object, with its catalog when
/// it lives in one (for rules keyed on the catalog owner).
pub(super) struct Resolved {
    pub kind: SecurableKind,
    pub authz: AuthzKind,
    pub id: Uuid,
    pub catalog: Option<Catalog>,
}

/// Which securable a request names.
#[derive(Clone, Copy, Debug)]
pub struct SecurableRef<'a> {
    pub securable_type: &'a str,
    pub full_name: &'a str,
}

#[derive(Clone)]
pub struct PermissionService {
    core: Arc<Core>,
}

impl PermissionService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        PermissionService { core }
    }

    /// Callers holding MANAGE see every assignment; others see only their
    /// own. A securable the caller cannot see answers NOT_FOUND (`visible`).
    pub async fn get(
        &self,
        p: &Principal,
        target: SecurableRef<'_>,
        principal_filter: Option<&str>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("getPermissions", p).await?;
        let kind = SecurableKind::parse(target.securable_type)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let r = securable(uow.as_mut(), kind, target.full_name).await?;
        let manage = access::visible_one(&g, AccessPath::Manage, kind, r.id).await?;
        let grants = uow.grants().list(kind, r.id).await?;
        let own = grants.iter().any(|gr| gr.principal == p.name);
        if !(manage || own || sees(&g, &r).await?) {
            return Err(hidden(kind, target.full_name));
        }
        Ok(assignments(
            grants
                .into_iter()
                .filter(|gr| manage || gr.principal == p.name)
                .filter(|gr| principal_filter.is_none_or(|f| gr.principal == f)),
        ))
    }

    pub async fn update(
        &self,
        p: &Principal,
        target: SecurableRef<'_>,
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("updatePermissions", p).await?;
        let kind = SecurableKind::parse(target.securable_type)?;
        let parsed = parse_changes(&changes, kind)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let r = securable(uow.as_mut(), kind, target.full_name).await?;
        only_grantable_on_system(&parsed, &r)?;
        ensure_supported(self.core.authorizer(), &parsed, &r, kind)?;
        access::require(&g, AccessPath::Manage, Target::of(kind, r.id)).await?;
        external_use_granted_by_owner(&g, uow.as_mut(), &parsed, &r).await?;
        let ops = apply_changes(uow.as_mut(), p, &parsed, (kind, &r)).await?;
        uow.outbox().enqueue(&ops).await?;
        let grants = uow.grants().list(kind, r.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(assignments(grants))
    }
}

/// Whether the caller holds the securable's get* privilege (security review
/// 2026-12-11, finding 9: the permissions endpoints were an existence
/// oracle). It only hides existence and grants nothing, so it is asked about
/// the caller through `explain`; the operations' own x-authz checks (MANAGE)
/// still decide what is shown.
pub(super) async fn sees(g: &Guard<'_>, r: &Resolved) -> AppResult<bool> {
    // The privilege the securable's get* operation checks (browse_metadata:
    // getCatalog BROWSE, getSchema and getTable READ METADATA); none on the metastore.
    let browse = descriptor(r.kind).browse;
    let Some(relation) = browse.and_then(|p| p.check_relation()) else {
        return Ok(true);
    };
    let question = Question::new(relation, r.authz, r.id);
    let caller = g.principal().name.clone();
    let answers = g.explain(&caller, &[question]).await?;
    Ok(answers.first().copied().unwrap_or(false))
}

/// The NOT_FOUND a hidden securable answers, as its get* operation would.
pub(super) fn hidden(kind: SecurableKind, full_name: &str) -> AppError {
    let missing = match kind {
        SecurableKind::Catalog => Missing::Catalog,
        SecurableKind::Schema => Missing::Schema,
        SecurableKind::Table => Missing::Table,
        SecurableKind::Metastore => Missing::Metastore,
        other => Missing::Object(other.as_str()),
    };
    AppError::not_found(missing, full_name)
}

fn parse_changes(
    changes: &[RawChange],
    kind: SecurableKind,
) -> AppResult<Vec<PermissionsChange<Privilege>>> {
    let mut parsed = Vec::with_capacity(changes.len());
    for c in changes {
        parsed.push(privilege_change(&c.principal, &c.add, &c.remove, kind)?);
    }
    Ok(parsed)
}

/// business-spec system_catalog.grantable: on the system catalog and
/// anything in it, only those privileges are granted or revoked.
fn only_grantable_on_system(
    parsed: &[PermissionsChange<Privilege>],
    r: &Resolved,
) -> AppResult<()> {
    let on_system = r
        .catalog
        .as_ref()
        .is_some_and(|c| system::is_system_catalog(&c.name));
    if !on_system {
        return Ok(());
    }
    for c in parsed {
        system::check_grantable(c.add.iter().chain(&c.remove))?;
    }
    Ok(())
}

/// Refuse privileges the authorization model does not carry yet.
fn ensure_supported(
    authorizer: &dyn Authorizer,
    parsed: &[PermissionsChange<Privilege>],
    r: &Resolved,
    kind: SecurableKind,
) -> AppResult<()> {
    for c in parsed {
        for privilege in c.add.iter().chain(&c.remove) {
            if !authorizer.has_relation(r.authz.as_str(), &privilege.grant_relation()) {
                return Err(AppError::invalid(format!(
                    "INVALID_PARAMETER_VALUE: {} on a {} is not supported yet",
                    privilege.name(),
                    kind.as_str()
                )));
            }
        }
    }
    Ok(())
}

/// business-spec privileges[EXTERNAL USE SCHEMA].granted_by: only the owner
/// of the catalog (a user, or a member of the owning group) may grant or
/// revoke it, even when the caller holds MANAGE. The owner is compared by
/// its tuple subject, never by display name (finding 5). The system
/// catalog's owner is the reserved principal, so there a metastore admin
/// (MANAGE on the metastore) grants it in the owner's place
/// (business-spec system_catalog).
async fn external_use_granted_by_owner(
    g: &Guard<'_>,
    uow: &mut dyn CatalogUnitOfWork,
    parsed: &[PermissionsChange<Privilege>],
    r: &Resolved,
) -> AppResult<()> {
    let p = g.principal();
    let touches = parsed.iter().any(|c| {
        c.add
            .iter()
            .chain(&c.remove)
            .any(|x| *x == Privilege::ExternalUseSchema)
    });
    let Some(catalog) = r.catalog.as_ref().filter(|_| touches) else {
        return Ok(());
    };
    if system::is_system_catalog(&catalog.name) {
        let ms = resolve::metastore(uow).await?;
        let metastore = Target::of(SecurableKind::Metastore, ms.id);
        if access::permits(g, AccessPath::Manage, metastore).await? {
            return Ok(());
        }
    }
    let owner = match &catalog.owner_subject {
        Some(subject) => subject.clone(),
        None => subjects::subject(uow, &catalog.audit.owner).await?,
    };
    if subjects::holds(uow, &p.name, &owner).await? {
        return Ok(());
    }
    Err(AppError::PermissionDenied(
        "PERMISSION_DENIED: only the catalog owner can grant EXTERNAL USE SCHEMA.".into(),
    ))
}

/// Record grant rows and return the tuple operations they derive. A new row
/// stores the subject its tuple is written with; a revoke deletes the tuple
/// of the subject its row stored.
async fn apply_changes(
    uow: &mut dyn CatalogUnitOfWork,
    p: &Principal,
    parsed: &[PermissionsChange<Privilege>],
    target: (SecurableKind, &Resolved),
) -> AppResult<Vec<TupleOp>> {
    let (kind, r) = target;
    let on = object(r.authz, r.id);
    let mut ops = Vec::new();
    for c in parsed {
        for privilege in &c.remove {
            let Some(stored) = uow
                .grants()
                .remove(kind, r.id, &grant(c, privilege))
                .await?
            else {
                continue;
            };
            let subject = subjects::of_row(uow, &c.principal, stored).await?;
            let t = RelationTuple::new(subject, privilege.grant_relation(), on.clone());
            ops.push(TupleOp::Delete(t));
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for privilege in &c.add {
            let new = grant(c, privilege);
            let row = NewGrant {
                grant: &new,
                subject: &subject,
                granted_by: &p.name,
            };
            if uow.grants().add(kind, r.id, row).await? {
                let t = RelationTuple::new(subject.clone(), privilege.grant_relation(), on.clone());
                ops.push(TupleOp::Write(t));
            }
        }
    }
    Ok(ops)
}

fn grant(c: &PermissionsChange<Privilege>, privilege: &Privilege) -> Grant {
    Grant {
        principal: c.principal.clone(),
        privilege: privilege.name().to_string(),
    }
}

/// Resolve a securable by UC type and full name to its authorization object.
pub(super) async fn securable(
    uow: &mut dyn CatalogUnitOfWork,
    kind: SecurableKind,
    full_name: &str,
) -> AppResult<Resolved> {
    let resolved = |authz, id, catalog| Resolved {
        kind,
        authz,
        id,
        catalog,
    };
    match kind {
        SecurableKind::Metastore => {
            let ms = resolve::metastore(uow).await?;
            if full_name != ms.id.to_string() && full_name != ms.name {
                return Err(AppError::not_found(Missing::Metastore, full_name));
            }
            Ok(resolved(AuthzKind::Metastore, ms.id, None))
        }
        SecurableKind::Catalog => {
            let c = resolve::catalog(uow, Name::parse(full_name)?.as_str()).await?;
            Ok(resolved(AuthzKind::Catalog, c.id, Some(c)))
        }
        SecurableKind::Schema => {
            let n = SchemaFullName::parse(full_name)?;
            let (c, s) = resolve::schema(uow, n.catalog.as_str(), n.schema.as_str()).await?;
            Ok(resolved(AuthzKind::Schema, s.id, Some(c)))
        }
        SecurableKind::Table => {
            let n = TableFullName::parse(full_name)?;
            let (c, _, t) = resolve::table_by_name(uow, &n, false).await?;
            Ok(resolved(AuthzKind::Table, t.id, Some(c)))
        }
        other if super::objects::serves(other) => {
            let (o, c) = super::objects::resolve_object(uow, other, full_name).await?;
            let authz = crate::domain::descriptor(other)
                .authz_type
                .ok_or_else(|| AppError::internal("served type without an authz type"))?;
            Ok(resolved(authz, o.id, c))
        }
        other => Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: securable type {} is not served yet",
            other.as_str()
        ))),
    }
}
