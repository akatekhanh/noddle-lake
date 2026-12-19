//! Q&A space ACLs (workspace_objects qa_space, phase 16): CAN_VIEW < CAN_RUN <
//! CAN_EDIT < CAN_MANAGE < IS_OWNER. Rows in qa_space_acl are the source of
//! the g_* tuples; the owner is the space's owner column. The
//! permissions API (object_type qa-spaces) reads and changes them here.

use uuid::Uuid;

use super::load;
use crate::application::Core;
use crate::domain::qa_spaces::{QaSpace, QaSpaceLevel, qa_space_change};
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AuthzKind, Grant, PermissionsChange, Principal, PrivilegeAssignment, RelationTuple, TupleOp,
};

/// The levels asked of the authorizer, highest first.
pub(super) const ASKED: [QaSpaceLevel; 4] = [
    QaSpaceLevel::CanManage,
    QaSpaceLevel::CanEdit,
    QaSpaceLevel::CanRun,
    QaSpaceLevel::CanView,
];

/// What the caller holds on each space (None: not even CAN_VIEW).
/// Asked of the authorizer, so group grants and the workspace-admin rule
/// count (Guard::explain describes, it never decides the request).
pub(crate) async fn levels(
    g: &Guard<'_>,
    spaces: &[QaSpace],
) -> AppResult<Vec<Option<QaSpaceLevel>>> {
    let p = g.principal();
    let questions: Vec<Question> = spaces
        .iter()
        .flat_map(|d| ASKED.map(|l| Question::new(l.check_relation(), AuthzKind::QaSpace, d.id)))
        .collect();
    let answers = g.explain(&p.name, &questions).await?;
    if answers.len() != questions.len() {
        return Err(AppError::internal("authorizer answered a different count"));
    }
    Ok(spaces
        .iter()
        .zip(answers.chunks(ASKED.len()))
        .map(|(d, held)| {
            if d.owner == p.name {
                return Some(QaSpaceLevel::IsOwner);
            }
            ASKED
                .iter()
                .zip(held)
                .find(|(_, yes)| **yes)
                .map(|(l, _)| *l)
        })
        .collect())
}

/// The caller's level on one space.
pub(crate) async fn level_of(g: &Guard<'_>, d: &QaSpace) -> AppResult<Option<QaSpaceLevel>> {
    Ok(levels(g, std::slice::from_ref(d)).await?.pop().flatten())
}

/// Delete every ACL row of a space; returns the tuple deletes.
pub(super) async fn revoke_all(uow: &mut dyn UnitOfWork, id: Uuid) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::QaSpace, id);
    let mut ops = Vec::new();
    for (principal, level) in uow.qa_spaces().acl(id).await? {
        let Some(stored) = uow.qa_spaces().acl_remove(id, &principal, level).await? else {
            continue;
        };
        let subject = subjects::of_row(uow, &principal, stored).await?;
        ops.push(TupleOp::Delete(RelationTuple::new(
            subject,
            level.grant_relation()?,
            on.clone(),
        )));
    }
    Ok(ops)
}

/// The caller manages the space (owner, CAN_MANAGE or a workspace
/// admin), or PERMISSION_DENIED.
async fn require_manage(g: &Guard<'_>, p: &Principal, d: &QaSpace) -> AppResult<()> {
    let q = Question::new(
        QaSpaceLevel::CanManage.check_relation(),
        AuthzKind::QaSpace,
        d.id,
    );
    if g.explain(&p.name, &[q]).await?.first() == Some(&true) {
        return Ok(());
    }
    Err(AppError::PermissionDenied(
        "PERMISSION_DENIED: you need CAN_MANAGE on this Q&A space to see or change its permissions."
            .into(),
    ))
}

/// The ACL as assignments, the owner shown as IS_OWNER.
async fn assignments(uow: &mut dyn UnitOfWork, d: &QaSpace) -> AppResult<Vec<PrivilegeAssignment>> {
    let mut rows = uow.qa_spaces().acl(d.id).await?;
    rows.push((d.owner.clone(), QaSpaceLevel::IsOwner));
    let grants = rows.into_iter().map(|(principal, level)| Grant {
        principal,
        privilege: level.name().to_string(),
    });
    Ok(lake_kernel::domain::acl::assignments(grants))
}

async fn acl_changes(
    uow: &mut dyn UnitOfWork,
    id: Uuid,
    parsed: &[PermissionsChange<QaSpaceLevel>],
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::QaSpace, id);
    let mut ops = Vec::new();
    for c in parsed {
        for level in &c.remove {
            let Some(stored) = uow.qa_spaces().acl_remove(id, &c.principal, *level).await? else {
                continue;
            };
            let subject = subjects::of_row(uow, &c.principal, stored).await?;
            let t = RelationTuple::new(subject, level.grant_relation()?, on.clone());
            ops.push(TupleOp::Delete(t));
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for level in &c.add {
            let added = uow
                .qa_spaces()
                .acl_add(id, &c.principal, *level, &subject)
                .await?;
            if added {
                let t = RelationTuple::new(subject.clone(), level.grant_relation()?, on.clone());
                ops.push(TupleOp::Write(t));
            }
        }
    }
    Ok(ops)
}

/// The direct entries of a space, for a caller who manages it.
pub(crate) async fn direct(
    uow: &mut dyn UnitOfWork,
    (g, p): (&Guard<'_>, &Principal),
    id: &str,
) -> AppResult<Vec<PrivilegeAssignment>> {
    let d = load(uow, id).await?;
    require_manage(g, p, &d).await?;
    assignments(uow, &d).await
}

/// Apply permissions-API changes (CAN_VIEW, CAN_RUN, CAN_EDIT,
/// CAN_MANAGE; IS_OWNER is refused) with their tuples in one commit.
pub(crate) async fn change(
    core: &Core,
    (g, p): (&Guard<'_>, &Principal),
    id: &str,
    changes: &[RawChange],
) -> AppResult<Vec<PrivilegeAssignment>> {
    let mut parsed = Vec::with_capacity(changes.len());
    for c in changes {
        parsed.push(qa_space_change(&c.principal, &c.add, &c.remove)?);
    }
    let mut uow = core.begin(p.tenant).await?;
    let d = load(uow.as_mut(), id).await?;
    require_manage(g, p, &d).await?;
    let ops = acl_changes(uow.as_mut(), d.id, &parsed).await?;
    uow.outbox().enqueue(&ops).await?;
    let result = assignments(uow.as_mut(), &d).await?;
    core.commit(uow, p.tenant).await?;
    Ok(result)
}
