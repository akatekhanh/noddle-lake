//! Helpers of the compute service: the views it answers with, and the
//! compute principal's workspace membership.

use uuid::Uuid;

use crate::application::identity::entitlements;
use crate::domain::compute::{Compute, ComputeLevel, ComputeView, HeldCompute};
use crate::domain::identity::Entitlement;
use crate::ports::UnitOfWork;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AdminLevel, AuthzKind, Principal, RelationTuple, TupleOp};

/// Attach live counts and the caller's level; levels above the check made
/// are asked of the authorizer, so group grants count (Guard::explain).
pub(super) async fn views(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    computes: Vec<Compute>,
) -> AppResult<Vec<ComputeView>> {
    const ASKED: [ComputeLevel; 3] = [
        ComputeLevel::CanManage,
        ComputeLevel::CanMonitor,
        ComputeLevel::CanUse,
    ];
    let p = g.principal();
    let ids: Vec<Uuid> = computes.iter().map(|c| c.id).collect();
    let counts = uow.computes().job_counts(&ids).await?;
    let mut questions = Vec::with_capacity(ids.len() * ASKED.len());
    for id in &ids {
        for level in ASKED {
            questions.push(Question::new(
                level.check_relation(),
                AuthzKind::Compute,
                *id,
            ));
        }
    }
    let answers = g.explain(&p.name, &questions).await?;
    if answers.len() != questions.len() || counts.len() != ids.len() {
        return Err(AppError::internal("authorizer answered a different count"));
    }
    let mut out = Vec::with_capacity(computes.len());
    for ((compute, a), n) in computes
        .into_iter()
        .zip(answers.chunks(ASKED.len()))
        .zip(counts)
    {
        let held = HeldCompute {
            owner: compute.owner == p.name,
            manage: a.first().copied().unwrap_or(false),
            monitor: a.get(1).copied().unwrap_or(false),
            can_use: a.get(2).copied().unwrap_or(false),
        };
        out.push(ComputeView {
            caller_level: held.highest(),
            running_jobs: n.running,
            queued_jobs: n.queued,
            compute,
        });
    }
    Ok(out)
}

pub(super) async fn view_of(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    c: Compute,
) -> AppResult<ComputeView> {
    views(g, uow, vec![c])
        .await?
        .pop()
        .ok_or_else(|| AppError::internal("compute view lost its compute"))
}

/// The compute principal becomes a MEMBER of its workspace, so it passes
/// the workspace gate; its catalog access is whatever it is granted.
pub(super) async fn join_workspace(
    uow: &mut dyn UnitOfWork,
    workspace: Uuid,
    principal: &str,
) -> AppResult<Vec<TupleOp>> {
    let subject = user(principal);
    let added = uow
        .workspaces()
        .add_member(workspace, principal, AdminLevel::Member, &subject)
        .await?;
    let tuple = RelationTuple::new(
        subject,
        AdminLevel::Member.grant_relation(),
        object(AuthzKind::Workspace, workspace),
    );
    Ok(if added {
        vec![TupleOp::Write(tuple)]
    } else {
        vec![]
    })
}

pub(super) async fn leave_workspace(
    uow: &mut dyn UnitOfWork,
    workspace: Uuid,
    principal: &str,
) -> AppResult<Vec<TupleOp>> {
    let removed = uow
        .workspaces()
        .remove_member(workspace, principal, AdminLevel::Member)
        .await?;
    Ok(removed
        .map(|stored| {
            let subject = stored.0.unwrap_or_else(|| user(principal));
            TupleOp::Delete(RelationTuple::new(
                subject,
                AdminLevel::Member.grant_relation(),
                object(AuthzKind::Workspace, workspace),
            ))
        })
        .into_iter()
        .collect())
}

/// The refusal of a job pool to a caller without WORKSPACE_ACCESS (the
/// gate's wording).
pub(super) const NO_WORKSPACE_ACCESS: &str =
    "PERMISSION_DENIED: this needs the WORKSPACE_ACCESS entitlement in this workspace.";

/// SQL_ACCESS without WORKSPACE_ACCESS reaches SQL warehouses only: the
/// SQL editor lists them, job pools stay data engineering (entitlements).
pub(super) async fn warehouses_only(uow: &mut dyn UnitOfWork, p: &Principal) -> AppResult<bool> {
    let held = entitlements(uow, p.tenant.workspace_id, &p.name).await?;
    Ok(!held.holds(Entitlement::WorkspaceAccess))
}
