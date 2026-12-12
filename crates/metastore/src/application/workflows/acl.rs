//! Workflow ACLs (workspace_objects workflow): CAN_VIEW < CAN_MANAGE_RUN <
//! CAN_MANAGE < IS_OWNER. Rows in workflow_acl are the source of the g_*
//! tuples; the owner is the workflow's owner column.

use uuid::Uuid;

use super::{WorkflowService, load};
use crate::domain::workflow::Workflow;
use crate::domain::{AclLevel, Held, acl_change};
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AuthzKind, Grant, PermissionsChange, Principal, PrivilegeAssignment, RelationTuple, TupleOp,
};

/// What the caller holds on each workflow (None: nothing, not even CAN_VIEW).
/// Asked of the authorizer, so group grants and the workspace-admin rule
/// count; these describe the workflows (Guard::explain).
pub(super) async fn levels(
    g: &Guard<'_>,
    workflows: &[Workflow],
) -> AppResult<Vec<Option<AclLevel>>> {
    const ASKED: [AclLevel; 3] = [
        AclLevel::CanManage,
        AclLevel::CanManageRun,
        AclLevel::CanView,
    ];
    let p = g.principal();
    let questions: Vec<Question> = workflows
        .iter()
        .flat_map(|w| ASKED.map(|l| Question::new(l.check_relation(), AuthzKind::Workflow, w.id)))
        .collect();
    let answers = g.explain(&p.name, &questions).await?;
    if answers.len() != questions.len() {
        return Err(AppError::internal("authorizer answered a different count"));
    }
    Ok(workflows
        .iter()
        .zip(answers.chunks(ASKED.len()))
        .map(|(w, a)| {
            Held {
                owner: w.owner == p.name,
                manage: a.first().copied().unwrap_or(false),
                manage_run: a.get(1).copied().unwrap_or(false),
                view: a.get(2).copied().unwrap_or(false),
            }
            .highest()
        })
        .collect())
}

/// The caller's level on one workflow.
pub async fn level_of(g: &Guard<'_>, w: &Workflow) -> AppResult<Option<AclLevel>> {
    Ok(levels(g, std::slice::from_ref(w)).await?.pop().flatten())
}

/// Delete every ACL row of a workflow; returns the tuple deletes.
pub(super) async fn revoke_all(uow: &mut dyn UnitOfWork, id: Uuid) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Workflow, id);
    let mut ops = Vec::new();
    for (principal, level) in uow.workflows().acl(id).await? {
        let Some(stored) = uow.workflows().acl_remove(id, &principal, level).await? else {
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

async fn acl_changes(
    uow: &mut dyn UnitOfWork,
    id: Uuid,
    parsed: &[PermissionsChange<AclLevel>],
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Workflow, id);
    let mut ops = Vec::new();
    for c in parsed {
        for level in &c.remove {
            let Some(stored) = uow.workflows().acl_remove(id, &c.principal, *level).await? else {
                continue;
            };
            let subject = subjects::of_row(uow, &c.principal, stored).await?;
            ops.push(TupleOp::Delete(RelationTuple::new(
                subject,
                level.grant_relation()?,
                on.clone(),
            )));
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for level in &c.add {
            if uow
                .workflows()
                .acl_add(id, &c.principal, *level, &subject)
                .await?
            {
                let t = RelationTuple::new(subject.clone(), level.grant_relation()?, on.clone());
                ops.push(TupleOp::Write(t));
            }
        }
    }
    Ok(ops)
}

/// The ACL as assignments, the owner shown as IS_OWNER.
async fn assignments(
    uow: &mut dyn UnitOfWork,
    w: &Workflow,
) -> AppResult<Vec<PrivilegeAssignment>> {
    let mut rows = uow.workflows().acl(w.id).await?;
    rows.push((w.owner.clone(), AclLevel::IsOwner));
    let grants = rows.into_iter().map(|(principal, level)| Grant {
        principal,
        privilege: level.name().to_string(),
    });
    Ok(lake_kernel::domain::acl::assignments(grants))
}

impl WorkflowService {
    pub async fn get_permissions(
        &self,
        p: &Principal,
        id: &str,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("getWorkflowPermissions", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_MANAGE", AuthzKind::Workflow, wf.id)
            .await?;
        assignments(uow.as_mut(), &wf).await
    }

    /// add/remove CAN_VIEW, CAN_MANAGE_RUN, CAN_MANAGE; IS_OWNER is refused.
    pub async fn update_permissions(
        &self,
        p: &Principal,
        id: &str,
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("updateWorkflowPermissions", p).await?;
        let mut parsed = Vec::with_capacity(changes.len());
        for c in &changes {
            parsed.push(acl_change(&c.principal, &c.add, &c.remove)?);
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_MANAGE", AuthzKind::Workflow, wf.id)
            .await?;
        let ops = acl_changes(uow.as_mut(), wf.id, &parsed).await?;
        uow.outbox().enqueue(&ops).await?;
        let result = assignments(uow.as_mut(), &wf).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(result)
    }
}
