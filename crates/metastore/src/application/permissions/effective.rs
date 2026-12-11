//! getEffectivePermissions: what one principal holds on a securable and why.
//! OpenFGA's can_* relations decide which privileges are effective (with the
//! principal placed in the calling workspace, so bindings and the USE
//! CATALOG / USE SCHEMA requirements apply); domain::effective explains them
//! from the grants and owners of the securable and its ancestors.

use std::collections::BTreeMap;

use super::super::authz::{Guard, Question};
use super::super::{AppError, AppResult, resolve, subjects};
use super::{PermissionService, Resolved, SecurableRef, hidden, securable, sees};
use crate::domain::effective::{EffectivePrivilege, Holder, Level, Subject, explain};
use crate::domain::{
    AuthzKind, Principal, PrincipalName, Privilege, SchemaFullName, SecurableKind, TableFullName,
};
use crate::ports::{Authorizer, UnitOfWork};

/// The answer of getEffectivePermissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectivePermissions {
    pub principal: String,
    pub privileges: Vec<EffectivePrivilege>,
}

impl PermissionService {
    /// MANAGE on the securable is required only when `principal` names
    /// someone other than the caller. A securable the caller cannot see
    /// answers NOT_FOUND first, so the answer reveals nothing about it.
    pub async fn effective(
        &self,
        p: &Principal,
        target: SecurableRef<'_>,
        principal: Option<&str>,
    ) -> AppResult<EffectivePermissions> {
        let g = self.core.guard("getEffectivePermissions", p).await?;
        let kind = SecurableKind::parse(target.securable_type)?;
        let who = match principal.filter(|s| !s.is_empty()) {
            Some(name) => PrincipalName::parse(name)?.into_string(),
            None => p.name.clone(),
        };
        let mut uow = self.core.begin(p.tenant).await?;
        let r = securable(uow.as_mut(), kind, target.full_name).await?;
        // MANAGE is asked only when it decides something: asking about
        // someone else, or a securable the caller otherwise cannot see.
        let visible = visible_to_caller(uow.as_mut(), &g, kind, &r).await?;
        let manage = if who != p.name || !visible {
            g.allowed("check any MANAGE", r.authz, r.id).await?
        } else {
            false
        };
        if !(manage || visible) {
            return Err(hidden(kind, target.full_name));
        }
        if who != p.name && !manage {
            return Err(AppError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have MANAGE on this {}.",
                r.authz.as_str()
            )));
        }
        let held = effective_privileges(&g, self.core.deps.authorizer.as_ref(), &who, &r).await?;
        let chain = ancestry(uow.as_mut(), kind, target.full_name).await?;
        let subject = subject_of(uow.as_mut(), &g, &who, &chain).await?;
        let privileges = held
            .into_iter()
            .map(|privilege| EffectivePrivilege {
                privilege,
                sources: explain(privilege, &chain, &subject),
            })
            .collect();
        Ok(EffectivePermissions {
            principal: who,
            privileges,
        })
    }
}

/// Without MANAGE, the caller sees a securable it holds a direct grant on
/// or holds its get* privilege on (permissions::sees).
async fn visible_to_caller(
    uow: &mut dyn UnitOfWork,
    g: &Guard<'_>,
    kind: SecurableKind,
    r: &Resolved,
) -> AppResult<bool> {
    let caller = &g.principal().name;
    let grants = uow.grants().list(kind, r.id).await?;
    if grants.iter().any(|gr| gr.principal == *caller) {
        return Ok(true);
    }
    sees(g, r).await
}

/// Privileges that apply to the securable and that the model checks on it.
fn candidates(authorizer: &dyn Authorizer, r: &Resolved, kind: SecurableKind) -> Vec<Privilege> {
    Privilege::ALL
        .into_iter()
        .filter(|p| p.applies_to().contains(&kind))
        .filter(|p| {
            p.check_relation()
                .is_some_and(|rel| authorizer.has_relation(r.authz.as_str(), &rel))
        })
        .collect()
}

/// The candidates OpenFGA says `who` holds.
async fn effective_privileges(
    g: &Guard<'_>,
    authorizer: &dyn Authorizer,
    who: &str,
    r: &Resolved,
) -> AppResult<Vec<Privilege>> {
    let kind = securable_kind(r.authz);
    let candidates = candidates(authorizer, r, kind);
    let questions: Vec<Question> = candidates
        .iter()
        .filter_map(|p| p.check_relation())
        .map(|rel| Question::new(rel, r.authz, r.id))
        .collect();
    let answers = g.explain(who, &questions).await?;
    Ok(candidates
        .into_iter()
        .zip(answers)
        .filter_map(|(p, ok)| ok.then_some(p))
        .collect())
}

fn securable_kind(authz: AuthzKind) -> SecurableKind {
    match authz {
        AuthzKind::Catalog => SecurableKind::Catalog,
        AuthzKind::Schema => SecurableKind::Schema,
        AuthzKind::Table => SecurableKind::Table,
        _ => SecurableKind::Metastore,
    }
}

async fn level(
    uow: &mut dyn UnitOfWork,
    kind: SecurableKind,
    id: uuid::Uuid,
    full_name: String,
    owner: Option<String>,
) -> AppResult<Level> {
    Ok(Level {
        kind,
        grants: uow.grants().list(kind, id).await?,
        full_name,
        owner,
    })
}

/// The securable and its ancestors up to the catalog (metastore grants do
/// not inherit), nearest first.
async fn ancestry(
    uow: &mut dyn UnitOfWork,
    kind: SecurableKind,
    full_name: &str,
) -> AppResult<Vec<Level>> {
    use SecurableKind as K;
    let (c, s, t) = match kind {
        K::Metastore => {
            let ms = resolve::metastore(uow).await?;
            return Ok(vec![level(uow, K::Metastore, ms.id, ms.name, None).await?]);
        }
        K::Catalog => (resolve::catalog(uow, full_name).await?, None, None),
        K::Schema => {
            let n = SchemaFullName::parse(full_name)?;
            let (c, s) = resolve::schema(uow, n.catalog.as_str(), n.schema.as_str()).await?;
            (c, Some(s), None)
        }
        _ => {
            let n = TableFullName::parse(full_name)?;
            let (c, s, t) = resolve::table_by_name(uow, &n, false).await?;
            (c, Some(s), Some(t))
        }
    };
    let mut chain = Vec::with_capacity(3);
    if let Some(t) = t {
        let name = t.full_name();
        chain.push(level(uow, K::Table, t.id, name, Some(t.audit.owner)).await?);
    }
    if let Some(s) = s {
        let name = format!("{}.{}", c.name, s.name);
        chain.push(level(uow, K::Schema, s.id, name, Some(s.audit.owner)).await?);
    }
    let owner = Some(c.audit.owner);
    chain.push(level(uow, K::Catalog, c.id, c.name, owner).await?);
    Ok(chain)
}

/// Which names of the ancestry stand for `who`, and whether it administers
/// the metastore.
async fn subject_of(
    uow: &mut dyn UnitOfWork,
    g: &Guard<'_>,
    who: &str,
    chain: &[Level],
) -> AppResult<Subject> {
    let mut holders = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    for l in chain {
        names.extend(l.grants.iter().map(|gr| gr.principal.clone()));
        names.extend(l.owner.clone());
    }
    for name in names {
        if holders.contains_key(&name) {
            continue;
        }
        let holder = if name == who {
            Holder::Itself
        } else if subjects::is_or_in(uow, who, &name).await? {
            Holder::Group(name.clone())
        } else {
            continue;
        };
        holders.insert(name, holder);
    }
    let ms = resolve::metastore(uow).await?;
    let admin = Question::new("can_manage", AuthzKind::Metastore, ms.id);
    let is_admin = g
        .explain(who, &[admin])
        .await?
        .first()
        .copied()
        .unwrap_or(false);
    Ok(Subject {
        holders,
        metastore_admin: is_admin.then_some(ms.name),
    })
}
