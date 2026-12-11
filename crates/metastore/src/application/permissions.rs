//! Grants on securables (flows.grant, data_paths.grant_change).

mod effective;

pub use effective::EffectivePermissions;

use std::sync::Arc;

use uuid::Uuid;

use super::authz::{Guard, Question};
use super::{AppError, AppResult, Core, Missing, resolve, subjects};
use crate::domain::privilege::assignments;
use crate::domain::tuple::object;
use crate::domain::{
    AuthzKind, Catalog, Grant, Name, PermissionsChange, Principal, Privilege, PrivilegeAssignment,
    RelationTuple, SchemaFullName, SecurableKind, TableFullName, TupleOp,
};
use crate::ports::{Authorizer, NewGrant, UnitOfWork};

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
        let manage = g.filter_one("filter any MANAGE", r.authz, r.id).await?;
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
        ensure_supported(self.core.deps.authorizer.as_ref(), &parsed, &r, kind)?;
        g.check("check any MANAGE", r.authz, r.id).await?;
        external_use_granted_by_owner(uow.as_mut(), p, &parsed, &r).await?;
        let ops = apply_changes(uow.as_mut(), p, &parsed, (kind, &r)).await?;
        uow.outbox().enqueue(&ops).await?;
        let grants = uow.grants().list(kind, r.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(assignments(grants))
    }
}

/// The privilege a securable's get* operation checks (getCatalog BROWSE,
/// getSchema USE SCHEMA, getTable SELECT); None when everyone may see it.
fn visibility(authz: AuthzKind) -> Option<Privilege> {
    match authz {
        AuthzKind::Catalog => Some(Privilege::Browse),
        AuthzKind::Schema => Some(Privilege::UseSchema),
        AuthzKind::Table => Some(Privilege::Select),
        _ => None,
    }
}

/// Whether the caller holds the securable's get* privilege (security review
/// 2026-12-11, finding 9: the permissions endpoints were an existence
/// oracle). It only hides existence and grants nothing, so it is asked about
/// the caller through `explain`; the operations' own x-authz checks (MANAGE)
/// still decide what is shown.
pub(super) async fn sees(g: &Guard<'_>, r: &Resolved) -> AppResult<bool> {
    let Some(relation) = visibility(r.authz).and_then(|p| p.check_relation()) else {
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
        _ => Missing::Metastore,
    };
    AppError::not_found(missing, full_name)
}

fn parse_changes(
    changes: &[RawChange],
    kind: SecurableKind,
) -> AppResult<Vec<PermissionsChange<Privilege>>> {
    let mut parsed = Vec::with_capacity(changes.len());
    for c in changes {
        parsed.push(PermissionsChange::parse(
            &c.principal,
            &c.add,
            &c.remove,
            kind,
        )?);
    }
    Ok(parsed)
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
/// its tuple subject, never by display name (finding 5).
async fn external_use_granted_by_owner(
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    parsed: &[PermissionsChange<Privilege>],
    r: &Resolved,
) -> AppResult<()> {
    let touches = parsed.iter().any(|c| {
        c.add
            .iter()
            .chain(&c.remove)
            .any(|x| *x == Privilege::ExternalUseSchema)
    });
    let Some(catalog) = r.catalog.as_ref().filter(|_| touches) else {
        return Ok(());
    };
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
    uow: &mut dyn UnitOfWork,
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
    uow: &mut dyn UnitOfWork,
    kind: SecurableKind,
    full_name: &str,
) -> AppResult<Resolved> {
    let resolved = |authz, id, catalog| Resolved { authz, id, catalog };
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
        other => Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: securable type {} is not served yet",
            other.as_str()
        ))),
    }
}
