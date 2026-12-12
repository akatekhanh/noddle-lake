//! The ACLs of serving endpoints (CAN_VIEW < CAN_QUERY < CAN_MANAGE) and
//! vector search endpoints (CAN_USE < CAN_MANAGE) through the permissions
//! API (business-spec workspace_objects, permissions_api). Rows live in
//! serving_endpoint_acl / vector_search_endpoint_acl; their tuples reach
//! OpenFGA through the outbox. The creator owns the endpoint (a tuple, not
//! a row), so it never appears here and is never removed.

use std::collections::BTreeMap;

use uuid::Uuid;

use crate::domain::ai::{ServingLevel, VectorLevel};
use crate::domain::wsobjects::ObjectType;
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::{AppError, AppResult, Guard, Missing, Question, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, PrivilegeAssignment, RelationTuple, TupleOp};

/// Whether `t` is one of the two AI endpoint types.
pub(super) fn is_ai(t: ObjectType) -> bool {
    matches!(
        t,
        ObjectType::ServingEndpoints | ObjectType::VectorSearchEndpoints
    )
}

fn kind(t: ObjectType) -> AuthzKind {
    if t == ObjectType::ServingEndpoints {
        AuthzKind::ServingEndpoint
    } else {
        AuthzKind::VectorSearchEndpoint
    }
}

/// The endpoint `id` (a uuid) of the calling workspace, or NOT_FOUND.
async fn endpoint(uow: &mut dyn UnitOfWork, t: ObjectType, id: &str) -> AppResult<Uuid> {
    let missing = || AppError::not_found(Missing::Object(t.as_str()), id);
    let uuid = Uuid::parse_str(id).map_err(|_| missing())?;
    let found = if t == ObjectType::ServingEndpoints {
        uow.ai().endpoint_by_id(uuid).await?.is_some()
    } else {
        uow.ai().vector_endpoint_by_id(uuid).await?.is_some()
    };
    found.then_some(uuid).ok_or_else(missing)
}

/// The caller manages the endpoint (its creator, CAN_MANAGE or a
/// workspace admin), or PERMISSION_DENIED.
async fn require_manage(g: &Guard<'_>, p: &Principal, t: ObjectType, id: Uuid) -> AppResult<()> {
    let q = Question::new("can_manage", kind(t), id);
    if g.explain(&p.name, &[q]).await?.first() == Some(&true) {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: you need CAN_MANAGE on this {} to see or change its permissions.",
        t.as_str()
    )))
}

/// (principal, level, subject) rows of the endpoint's ACL.
async fn rows(
    uow: &mut dyn UnitOfWork,
    t: ObjectType,
    id: Uuid,
) -> AppResult<Vec<(String, &'static str, String)>> {
    Ok(if t == ObjectType::ServingEndpoints {
        let all = uow.ai().endpoint_acl(id).await?;
        all.into_iter().map(|(p, l, s)| (p, l.name(), s)).collect()
    } else {
        let all = uow.ai().vector_endpoint_acl(id).await?;
        all.into_iter().map(|(p, l, s)| (p, l.name(), s)).collect()
    })
}

fn grouped(rows: Vec<(String, &'static str, String)>) -> Vec<PrivilegeAssignment> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (principal, level, _) in rows {
        by.entry(principal).or_default().push(level.to_string());
    }
    by.into_iter()
        .map(|(principal, privileges)| PrivilegeAssignment {
            principal,
            privileges,
        })
        .collect()
}

/// Adds (true) or removes (false) one row; whether it changed.
async fn put(
    uow: &mut dyn UnitOfWork,
    (t, id): (ObjectType, Uuid),
    (principal, level, subject): (&str, &str, &str),
    add: bool,
) -> AppResult<bool> {
    let ai = uow.ai();
    Ok(if t == ObjectType::ServingEndpoints {
        let l = ServingLevel::parse(level)?;
        if add {
            let row = (principal.to_string(), l, subject.to_string());
            ai.put_endpoint_acl(id, row).await?
        } else {
            ai.remove_endpoint_acl(id, principal, l).await?
        }
    } else {
        let l = VectorLevel::parse(level)?;
        if add {
            let row = (principal.to_string(), l, subject.to_string());
            ai.put_vector_acl(id, row).await?
        } else {
            ai.remove_vector_acl(id, principal, l).await?
        }
    })
}

fn tuple(t: ObjectType, id: Uuid, subject: &str, level: &str) -> RelationTuple {
    let relation = format!("g_{}", level.to_ascii_lowercase());
    RelationTuple::new(subject.to_string(), relation, object(kind(t), id))
}

/// The direct entries of an AI endpoint, for a caller who manages it.
pub(super) async fn direct(
    uow: &mut dyn UnitOfWork,
    (g, p): (&Guard<'_>, &Principal),
    t: ObjectType,
    id: &str,
) -> AppResult<Vec<PrivilegeAssignment>> {
    let oid = endpoint(uow, t, id).await?;
    require_manage(g, p, t, oid).await?;
    Ok(grouped(rows(uow, t, oid).await?))
}

/// Applies the changes; returns the tuple operations they derive.
pub(super) async fn apply(
    uow: &mut dyn UnitOfWork,
    (g, p): (&Guard<'_>, &Principal),
    (t, id): (ObjectType, &str),
    changes: &[RawChange],
) -> AppResult<Vec<TupleOp>> {
    let oid = endpoint(uow, t, id).await?;
    require_manage(g, p, t, oid).await?;
    let current = rows(uow, t, oid).await?;
    let mut ops = Vec::new();
    for c in changes {
        for level in &c.remove {
            let stored = current
                .iter()
                .find(|(pr, l, _)| *pr == c.principal && l == level);
            if let Some((_, _, subject)) = stored
                && put(uow, (t, oid), (&c.principal, level, subject), false).await?
            {
                ops.push(TupleOp::Delete(tuple(t, oid, subject, level)));
            }
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for level in &c.add {
            if put(uow, (t, oid), (&c.principal, level, &subject), true).await? {
                ops.push(TupleOp::Write(tuple(t, oid, &subject, level)));
            }
        }
    }
    Ok(ops)
}
