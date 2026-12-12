//! Compute ACLs (business-spec workspace_objects.compute): CAN_USE,
//! CAN_MONITOR and CAN_MANAGE granted to users and groups. Rows and tuples
//! change in one unit of work; the tuples reach OpenFGA through the outbox
//! (P-SOT-02). IS_OWNER is the compute's owner and is never granted.

use uuid::Uuid;

use super::{ComputeService, load};
use crate::domain::compute::{Compute, ComputeLevel, compute_change};
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::{AppResult, subjects};
use lake_kernel::domain::acl::assignments;
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AuthzKind, Grant, PermissionsChange, Principal, PrivilegeAssignment, RelationTuple, TupleOp,
};

fn parse(changes: &[RawChange]) -> AppResult<Vec<PermissionsChange<ComputeLevel>>> {
    let mut parsed = Vec::with_capacity(changes.len());
    for c in changes {
        parsed.push(compute_change(&c.principal, &c.add, &c.remove)?);
    }
    Ok(parsed)
}

fn tuple(compute: Uuid, subject: String, level: ComputeLevel) -> AppResult<RelationTuple> {
    Ok(RelationTuple::new(
        subject,
        level.grant_relation()?,
        object(AuthzKind::Compute, compute),
    ))
}

/// Remove one row; the tuple of the subject it stored, if it existed.
async fn remove(
    uow: &mut dyn UnitOfWork,
    compute: Uuid,
    principal: &str,
    level: ComputeLevel,
) -> AppResult<Option<TupleOp>> {
    let removed = uow.computes().acl_remove(compute, principal, level).await?;
    let Some(stored) = removed else {
        return Ok(None);
    };
    let subject = subjects::of_row(uow, principal, stored).await?;
    Ok(Some(TupleOp::Delete(tuple(compute, subject, level)?)))
}

/// Record ACL rows and return the tuple operations they derive.
async fn apply(
    uow: &mut dyn UnitOfWork,
    compute: Uuid,
    parsed: &[PermissionsChange<ComputeLevel>],
) -> AppResult<Vec<TupleOp>> {
    let mut ops = Vec::new();
    for c in parsed {
        for level in &c.remove {
            ops.extend(remove(uow, compute, &c.principal, *level).await?);
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for level in &c.add {
            if uow
                .computes()
                .acl_add(compute, &c.principal, *level, &subject)
                .await?
            {
                ops.push(TupleOp::Write(tuple(compute, subject.clone(), *level)?));
            }
        }
    }
    Ok(ops)
}

/// The ACL as assignments, the owner shown as IS_OWNER.
async fn listing(uow: &mut dyn UnitOfWork, c: &Compute) -> AppResult<Vec<PrivilegeAssignment>> {
    let mut rows = uow.computes().acl(c.id).await?;
    rows.push((c.owner.clone(), ComputeLevel::IsOwner));
    Ok(assignments(rows.into_iter().map(|(principal, level)| {
        Grant {
            principal,
            privilege: level.name().to_string(),
        }
    })))
}

/// Tuple deletions for every granted row, when the compute goes away.
pub(super) async fn revoke_all(uow: &mut dyn UnitOfWork, compute: Uuid) -> AppResult<Vec<TupleOp>> {
    let rows = uow.computes().acl(compute).await?;
    let mut ops = Vec::with_capacity(rows.len());
    for (principal, level) in rows {
        ops.extend(remove(uow, compute, &principal, level).await?);
    }
    Ok(ops)
}

impl ComputeService {
    pub async fn get_permissions(
        &self,
        p: &Principal,
        id: &str,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("getComputePermissions", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = load(uow.as_mut(), id).await?;
        g.check("check compute CAN_MANAGE", AuthzKind::Compute, c.id)
            .await?;
        listing(uow.as_mut(), &c).await
    }

    /// Add or remove CAN_USE / CAN_MONITOR / CAN_MANAGE; IS_OWNER is
    /// refused before anything is read (INVALID_PARAMETER_VALUE).
    pub async fn update_permissions(
        &self,
        p: &Principal,
        id: &str,
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("updateComputePermissions", p).await?;
        let parsed = parse(&changes)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = load(uow.as_mut(), id).await?;
        g.check("check compute CAN_MANAGE", AuthzKind::Compute, c.id)
            .await?;
        let ops = apply(uow.as_mut(), c.id, &parsed).await?;
        uow.outbox().enqueue(&ops).await?;
        let result = listing(uow.as_mut(), &c).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(result)
    }
}
