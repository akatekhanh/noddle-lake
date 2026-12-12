//! Workspace assignments with entitlements and the entitlement gate
//! (business-spec entitlements; AC-ID-02).
//!
//! Gate mapping (an operation's first openapi tag, AreaNeed::of):
//! jobs, workflows, compute, oltp -> WORKSPACE_ACCESS; warehouse, insights
//! -> SQL_ACCESS; serving (marts) -> WORKSPACE_ACCESS or SQL_ACCESS;
//! createCompute -> ALLOW_COMPUTE_CREATE too; listComputes and getCompute
//! -> WORKSPACE_ACCESS or SQL_ACCESS (the SQL editor lists warehouses; the
//! compute service shows a caller without WORKSPACE_ACCESS sql_warehouse
//! computes only); ai -> any access entitlement
//! to list, read and query serving endpoints and vector indexes (CONSUMER_ACCESS
//! alone is the AI playground), WORKSPACE_ACCESS to create or change an AI
//! object; createDataToken -> any access entitlement (the playground's way
//! to the gateways); everything else -> any access entitlement.
//! Account-console operations (every check on the account) and
//! getCurrentPrincipal are not gated. A workspace with no assignment rows
//! (every workspace before phase 9) grants its members every entitlement.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::{IdentityService, missing};
use crate::domain::identity::{AreaNeed, Assignment, Entitlement, Entitlements};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AdminLevel, AuthzKind, Principal, PrincipalName, RelationTuple, TupleOp,
};

/// What the gate needs to know of one call.
#[derive(Clone, Copy, Debug)]
pub struct Admission<'a> {
    pub operation: &'a str,
    /// The operation's first openapi tag.
    pub tag: &'a str,
    /// The operation's declared checks.
    pub checks: &'a [&'a str],
}

impl Admission<'_> {
    /// Account-console operations and getCurrentPrincipal pass the gate.
    fn exempt(&self) -> bool {
        self.operation == "getCurrentPrincipal"
            || (!self.checks.is_empty()
                && self.checks.iter().all(|c| c.starts_with("check account ")))
    }
}

/// Names `principal` is known by in the account: itself and the groups it
/// belongs to, directly or through nested groups.
async fn names_of(uow: &mut dyn UnitOfWork, principal: &str) -> AppResult<BTreeSet<String>> {
    let groups = uow.groups().list(None).await?;
    let mut names = BTreeSet::from([principal.to_string()]);
    loop {
        let before = names.len();
        for g in &groups {
            if g.members.iter().any(|m| names.contains(m)) {
                names.insert(g.display_name.clone());
            }
        }
        if names.len() == before {
            return Ok(names);
        }
    }
}

/// The entitlements `principal` holds in `workspace`: direct plus through
/// groups; a member without an assignment holds the defaults; a workspace
/// without assignments (before phase 9) grants every entitlement.
pub(crate) async fn entitlements(
    uow: &mut dyn UnitOfWork,
    workspace: Uuid,
    principal: &str,
) -> AppResult<Entitlements> {
    if !uow.identity().has_assignments(workspace).await? {
        return Ok(Entitlements(Entitlement::ALL.to_vec()));
    }
    let names = names_of(uow, principal).await?;
    let mut held: BTreeSet<Entitlement> = BTreeSet::new();
    let mut assigned = false;
    for a in uow.identity().assignments(workspace).await? {
        if names.contains(&a.principal) {
            assigned = true;
            held.extend(a.entitlements);
        }
    }
    if !assigned {
        held.extend(Entitlement::DEFAULT);
    }
    let admin = uow
        .workspaces()
        .members(workspace)
        .await?
        .into_iter()
        .any(|(n, r)| r == AdminLevel::WorkspaceAdmin && names.contains(&n));
    if admin {
        held.insert(Entitlement::WorkspaceAdmin);
    }
    Ok(Entitlements(held.into_iter().collect()))
}

/// user, service_principal or group, as the assignment names it.
pub(crate) async fn principal_type(
    uow: &mut dyn UnitOfWork,
    principal: &str,
) -> AppResult<&'static str> {
    if let Ok(app) = Uuid::parse_str(principal)
        && uow.identity().sp_by_application(app).await?.is_some()
    {
        return Ok("service_principal");
    }
    if uow.directory().id_by_name(principal).await?.is_some() {
        return Ok("group");
    }
    Ok("user")
}

/// Membership tuples and rows that follow an assignment: MEMBER, plus
/// WORKSPACE_ADMIN exactly when the entitlements name it.
async fn membership_ops(
    uow: &mut dyn UnitOfWork,
    workspace: Uuid,
    principal: &str,
    roles: &[AdminLevel],
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Workspace, workspace);
    let mut ops = Vec::new();
    let subject = subjects::subject(uow, principal).await?;
    for role in [AdminLevel::Member, AdminLevel::WorkspaceAdmin] {
        let tuple = RelationTuple::new(subject.clone(), role.grant_relation(), on.clone());
        if roles.contains(&role) {
            let ws = uow.workspaces();
            if ws.add_member(workspace, principal, role, &subject).await? {
                ops.push(TupleOp::Write(tuple));
            }
        } else if let Some(stored) = uow
            .workspaces()
            .remove_member(workspace, principal, role)
            .await?
        {
            let old = subjects::of_row(uow, principal, stored).await?;
            ops.push(TupleOp::Delete(RelationTuple::new(
                old,
                role.grant_relation(),
                on.clone(),
            )));
        }
    }
    Ok(ops)
}

fn workspace_id(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw)
        .map_err(|_| AppError::not_found(lake_kernel::application::Missing::Workspace, raw))
}

impl IdentityService {
    pub async fn list_assignments(
        &self,
        p: &Principal,
        workspace: &str,
    ) -> AppResult<Vec<(Assignment, Entitlements)>> {
        let ws = workspace_id(workspace)?;
        let g = self.core.guard("listWorkspaceAssignments", p).await?;
        g.check("check workspace WORKSPACE_ADMIN", AuthzKind::Workspace, ws)
            .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut out = Vec::new();
        for a in uow.identity().assignments(ws).await? {
            let effective = entitlements(uow.as_mut(), ws, &a.principal).await?;
            out.push((a, effective));
        }
        Ok(out)
    }

    /// Assign a principal with these entitlements (replacing the previous
    /// ones); it becomes a MEMBER, and a WORKSPACE_ADMIN when named.
    pub async fn set_assignment(
        &self,
        p: &Principal,
        workspace: &str,
        principal: &str,
        raw: &[String],
    ) -> AppResult<Assignment> {
        let ws = workspace_id(workspace)?;
        let g = self.core.guard("setWorkspaceAssignment", p).await?;
        g.check("check workspace WORKSPACE_ADMIN", AuthzKind::Workspace, ws)
            .await?;
        let principal = PrincipalName::parse(principal)?.into_string();
        let mut list: Vec<Entitlement> = raw
            .iter()
            .map(|e| Entitlement::parse(e))
            .collect::<Result<_, _>>()?;
        if list.is_empty() {
            list = Entitlement::DEFAULT.to_vec();
        }
        list.sort();
        list.dedup();
        let mut uow = self.core.begin(p.tenant).await?;
        super::super::workspaces::load(uow.as_mut(), workspace).await?;
        let a = Assignment {
            workspace_id: ws,
            principal: principal.clone(),
            principal_type: principal_type(uow.as_mut(), &principal).await?.to_string(),
            entitlements: list,
        };
        let mut roles = vec![AdminLevel::Member];
        if a.entitlements.contains(&Entitlement::WorkspaceAdmin) {
            roles.push(AdminLevel::WorkspaceAdmin);
        }
        let ops = membership_ops(uow.as_mut(), ws, &principal, &roles).await?;
        uow.identity().put_assignment(&a).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(a)
    }

    /// Unassign: the principal leaves the workspace (both roles).
    pub async fn delete_assignment(
        &self,
        p: &Principal,
        workspace: &str,
        principal: &str,
    ) -> AppResult<()> {
        let ws = workspace_id(workspace)?;
        let g = self.core.guard("deleteWorkspaceAssignment", p).await?;
        g.check("check workspace WORKSPACE_ADMIN", AuthzKind::Workspace, ws)
            .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        if !uow.identity().delete_assignment(ws, principal).await? {
            return Err(missing("workspace_assignment", principal));
        }
        let ops = membership_ops(uow.as_mut(), ws, principal, &[]).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// The entitlement gate (and the deactivation check) of one call in the
    /// caller's workspace; PERMISSION_DENIED without the area's entitlement.
    pub async fn admit(&self, p: &Principal, call: Admission<'_>) -> AppResult<()> {
        let mut uow = self.core.begin(p.tenant).await?;
        if uow
            .identity()
            .user_by_name(&p.name)
            .await?
            .is_some_and(|u| !u.active)
        {
            return Err(AppError::Unauthenticated("the user is deactivated".into()));
        }
        if call.exempt() {
            return Ok(());
        }
        let held = entitlements(uow.as_mut(), p.tenant.workspace_id, &p.name).await?;
        let need = AreaNeed::of(call.operation, call.tag);
        if need.allowed(&held) {
            return Ok(());
        }
        Err(AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: this needs the {} entitlement in this workspace.",
            need.named()
        )))
    }
}
