//! Workspaces and their members (business-spec admin_scopes). Workspaces are
//! account-level objects; membership is the source of the workspace tuples.

use std::sync::Arc;

use uuid::Uuid;

use super::bootstrap::workspace_tuples;
use super::catalogs::PageRequest;
use super::paging::PageCursor;
use super::permissions::RawChange;
use super::{AppError, AppResult, Core, Missing, resolve, subjects};
use crate::domain::tuple::object;
use crate::domain::{
    AdminLevel, AuthzKind, Name, Principal, PrincipalName, RelationTuple, Tenant, TupleOp,
    Workspace,
};
use crate::ports::UnitOfWork;

pub const MAX_WORKSPACES: usize = 1000;

/// A principal and its roles in a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceMember {
    pub principal: String,
    pub roles: Vec<AdminLevel>,
}

/// One requested membership change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RoleChange {
    principal: String,
    add: Vec<AdminLevel>,
    remove: Vec<AdminLevel>,
}

#[derive(Clone)]
pub struct WorkspaceService {
    core: Arc<Core>,
}

impl WorkspaceService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        WorkspaceService { core }
    }

    /// Token resolution, not an operation: the workspace id behind a name in
    /// a token. Membership is checked by every guard afterwards.
    pub async fn id_by_name(&self, account_id: Uuid, name: &str) -> AppResult<Option<Uuid>> {
        let tenant = Tenant {
            account_id,
            workspace_id: Uuid::nil(),
        };
        let mut uow = self.core.begin(tenant).await?;
        Ok(uow.workspaces().by_name(name).await?.map(|w| w.id))
    }

    /// The creator becomes WORKSPACE_ADMIN; the workspace is attached to the
    /// account's metastore.
    pub async fn create(&self, p: &Principal, name: &str) -> AppResult<Workspace> {
        let g = self.core.guard("createWorkspace", p).await?;
        let name = Name::parse(name)?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let ws = Workspace {
            id: self.core.new_id(),
            name: name.to_string(),
            created_at: self.core.now(),
            created_by: p.name.clone(),
        };
        uow.workspaces().insert(&ws).await?;
        // The creator is always a user: RelationTuple::grant writes user:<id>.
        let creator = crate::domain::tuple::user(&p.name);
        uow.workspaces()
            .add_member(ws.id, &p.name, AdminLevel::WorkspaceAdmin, &creator)
            .await?;
        let mut ops: Vec<TupleOp> = workspace_tuples(p.tenant, ws.id, ms.id).into();
        ops.push(TupleOp::Write(RelationTuple::grant(
            &p.name,
            AdminLevel::WorkspaceAdmin.grant_relation(),
            AuthzKind::Workspace,
            ws.id,
        )));
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(ws)
    }

    /// The workspaces the caller is a MEMBER of.
    pub async fn list(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<(Vec<Workspace>, Option<String>)> {
        let g = self.core.guard("listWorkspaces", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_WORKSPACES,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.workspaces().list(cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|w| w.id).collect();
            let ok = g
                .filter("filter workspace MEMBER", AuthzKind::Workspace, &ids)
                .await?;
            cur.absorb(batch, ok, n, |w| w.name.clone());
        }
        Ok(cur.finish())
    }

    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<Workspace> {
        let g = self.core.guard("getWorkspace", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ws = load(uow.as_mut(), id).await?;
        g.check("check workspace MEMBER", AuthzKind::Workspace, ws.id)
            .await?;
        Ok(ws)
    }

    pub async fn members(&self, p: &Principal, id: &str) -> AppResult<Vec<WorkspaceMember>> {
        let g = self.core.guard("listWorkspaceMembers", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ws = load(uow.as_mut(), id).await?;
        g.check("check workspace MEMBER", AuthzKind::Workspace, ws.id)
            .await?;
        member_list(uow.as_mut(), ws.id).await
    }

    /// Add or remove MEMBER / WORKSPACE_ADMIN roles (rows and tuples in one commit).
    pub async fn update_members(
        &self,
        p: &Principal,
        id: &str,
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<WorkspaceMember>> {
        let g = self.core.guard("updateWorkspaceMembers", p).await?;
        let parsed = parse_role_changes(&changes)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ws = load(uow.as_mut(), id).await?;
        g.check(
            "check workspace WORKSPACE_ADMIN",
            AuthzKind::Workspace,
            ws.id,
        )
        .await?;
        let ops = role_ops(uow.as_mut(), ws.id, &parsed).await?;
        uow.outbox().enqueue(&ops).await?;
        let members = member_list(uow.as_mut(), ws.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(members)
    }
}

pub(super) async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Workspace> {
    let missing = || AppError::not_found(Missing::Workspace, id);
    let uuid = Uuid::parse_str(id).map_err(|_| missing())?;
    uow.workspaces().by_id(uuid).await?.ok_or_else(missing)
}

fn parse_role_changes(changes: &[RawChange]) -> AppResult<Vec<RoleChange>> {
    let parse = |levels: &[String]| -> AppResult<Vec<AdminLevel>> {
        let mut out = Vec::with_capacity(levels.len());
        for l in levels {
            out.push(AdminLevel::parse_workspace_role(l)?);
        }
        Ok(out)
    };
    let mut parsed = Vec::with_capacity(changes.len());
    for c in changes {
        let principal = PrincipalName::parse(&c.principal)?.into_string();
        parsed.push(RoleChange {
            principal,
            add: parse(&c.add)?,
            remove: parse(&c.remove)?,
        });
    }
    Ok(parsed)
}

async fn role_ops(
    uow: &mut dyn UnitOfWork,
    workspace: Uuid,
    parsed: &[RoleChange],
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Workspace, workspace);
    let mut ops = Vec::new();
    for c in parsed {
        for role in &c.remove {
            let removed = uow
                .workspaces()
                .remove_member(workspace, &c.principal, *role)
                .await?;
            let Some(stored) = removed else {
                continue;
            };
            let subject = subjects::of_row(uow, &c.principal, stored).await?;
            let t = RelationTuple::new(subject, role.grant_relation(), on.clone());
            ops.push(TupleOp::Delete(t));
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for role in &c.add {
            if uow
                .workspaces()
                .add_member(workspace, &c.principal, *role, &subject)
                .await?
            {
                let t = RelationTuple::new(subject.clone(), role.grant_relation(), on.clone());
                ops.push(TupleOp::Write(t));
            }
        }
    }
    Ok(ops)
}

pub(super) async fn member_list(
    uow: &mut dyn UnitOfWork,
    workspace: Uuid,
) -> AppResult<Vec<WorkspaceMember>> {
    let mut out: Vec<WorkspaceMember> = Vec::new();
    for (principal, role) in uow.workspaces().members(workspace).await? {
        match out.last_mut() {
            Some(last) if last.principal == principal => last.roles.push(role),
            _ => out.push(WorkspaceMember {
                principal,
                roles: vec![role],
            }),
        }
    }
    Ok(out)
}
