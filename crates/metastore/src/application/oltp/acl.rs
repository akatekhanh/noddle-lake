//! Database instance ACLs (business-spec workspace_objects.database_instance,
//! AC-OLTP-05): CAN_USE and CAN_MANAGE granted to users and groups. Rows and
//! tuples change in one unit of work; the tuples reach OpenFGA through the
//! outbox (P-SOT-02). IS_OWNER is the instance's owner and is never granted.

use uuid::Uuid;

use super::{OltpService, instance_by_name};
use crate::domain::{DatabaseInstance, InstanceLevel};
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::{AppResult, subjects};
use lake_kernel::domain::acl::assignments;
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AuthzKind, Grant, PermissionsChange, Principal, PrivilegeAssignment, RelationTuple, TupleOp,
};

fn parse(changes: &[RawChange]) -> AppResult<Vec<PermissionsChange<InstanceLevel>>> {
    let mut parsed = Vec::with_capacity(changes.len());
    for c in changes {
        parsed.push(crate::domain::oltp::instance_change(
            &c.principal,
            &c.add,
            &c.remove,
        )?);
    }
    Ok(parsed)
}

fn tuple(instance: Uuid, subject: String, level: InstanceLevel) -> AppResult<RelationTuple> {
    Ok(RelationTuple::new(
        subject,
        level.grant_relation()?,
        object(AuthzKind::DatabaseInstance, instance),
    ))
}

/// Remove one row; the tuple of the subject it stored, if it existed.
async fn remove(
    uow: &mut dyn UnitOfWork,
    instance: Uuid,
    principal: &str,
    level: InstanceLevel,
) -> AppResult<Option<TupleOp>> {
    let removed = uow
        .oltp()
        .instance_acl_remove(instance, principal, level)
        .await?;
    let Some(stored) = removed else {
        return Ok(None);
    };
    let subject = subjects::of_row(uow, principal, stored).await?;
    Ok(Some(TupleOp::Delete(tuple(instance, subject, level)?)))
}

/// Record ACL rows and return the tuple operations they derive.
async fn apply(
    uow: &mut dyn UnitOfWork,
    instance: Uuid,
    parsed: &[PermissionsChange<InstanceLevel>],
) -> AppResult<Vec<TupleOp>> {
    let mut ops = Vec::new();
    for c in parsed {
        for level in &c.remove {
            ops.extend(remove(uow, instance, &c.principal, *level).await?);
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for level in &c.add {
            if uow
                .oltp()
                .instance_acl_add(instance, &c.principal, *level, &subject)
                .await?
            {
                ops.push(TupleOp::Write(tuple(instance, subject.clone(), *level)?));
            }
        }
    }
    Ok(ops)
}

/// The ACL as assignments, the owner shown as IS_OWNER.
async fn listing(
    uow: &mut dyn UnitOfWork,
    i: &DatabaseInstance,
) -> AppResult<Vec<PrivilegeAssignment>> {
    let mut rows = uow.oltp().instance_acl(i.id).await?;
    rows.push((i.owner.clone(), InstanceLevel::IsOwner));
    Ok(assignments(rows.into_iter().map(|(principal, level)| {
        Grant {
            principal,
            privilege: level.name().to_string(),
        }
    })))
}

/// Tuple deletions for every granted row, when the instance goes away.
pub(super) async fn revoke_all(
    uow: &mut dyn UnitOfWork,
    instance: Uuid,
) -> AppResult<Vec<TupleOp>> {
    let rows = uow.oltp().instance_acl(instance).await?;
    let mut ops = Vec::with_capacity(rows.len());
    for (principal, level) in rows {
        ops.extend(remove(uow, instance, &principal, level).await?);
    }
    Ok(ops)
}

impl OltpService {
    pub async fn get_permissions(
        &self,
        p: &Principal,
        name: &str,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("getDatabaseInstancePermissions", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let instance = instance_by_name(uow.as_mut(), name).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        listing(uow.as_mut(), &instance).await
    }

    /// Add or remove CAN_USE / CAN_MANAGE; IS_OWNER is refused before
    /// anything is read (INVALID_PARAMETER_VALUE).
    pub async fn update_permissions(
        &self,
        p: &Principal,
        name: &str,
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self
            .core
            .guard("updateDatabaseInstancePermissions", p)
            .await?;
        let parsed = parse(&changes)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let instance = instance_by_name(uow.as_mut(), name).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        let ops = apply(uow.as_mut(), instance.id, &parsed).await?;
        uow.outbox().enqueue(&ops).await?;
        let result = listing(uow.as_mut(), &instance).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(result)
    }
}
