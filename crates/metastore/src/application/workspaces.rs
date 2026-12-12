//! Workspaces and their members (business-spec admin_scopes). Workspaces are
//! account-level objects; membership is the source of the workspace tuples.

use std::sync::Arc;

use uuid::Uuid;

use super::Core;
use super::bootstrap::workspace_tuples;
use super::tenancy;
use crate::domain::{DeploymentName, Workspace};
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_catalog::application::resolve;
use lake_kernel::application::PageRequest;
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AdminLevel, AuthzKind, Name, Principal, PrincipalName, RelationTuple, Tenant, TupleOp,
};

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
    /// account's metastore and runs on one data plane (phase 5: the managed
    /// one, or `data_plane_id` in a hybrid account), within the account's
    /// quotas (RESOURCE_EXHAUSTED past them, AC-TEN-04).
    /// [`Self::create_named`] with the default deployment name.
    pub async fn create(
        &self,
        p: &Principal,
        name: &str,
        data_plane_id: Option<&str>,
    ) -> AppResult<Workspace> {
        self.create_named(p, name, None, data_plane_id).await
    }

    /// `deployment_name` (web_app.hosts) is platform-unique: a taken one is
    /// ALREADY_EXISTS; without one the default rule picks it.
    pub async fn create_named(
        &self,
        p: &Principal,
        name: &str,
        deployment_name: Option<&str>,
        data_plane_id: Option<&str>,
    ) -> AppResult<Workspace> {
        let g = self.core.guard("createWorkspace", p).await?;
        let name = Name::parse(name)?;
        let requested = deployment_name.map(DeploymentName::parse).transpose()?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let account = tenancy::load(&self.core, p.tenant.account_id).await?;
        let plane = if tenancy::provisioning::is_bootstrap(&self.core, &account)
            && data_plane_id.is_none()
        {
            // The bootstrap account's workspaces run on the managed plane
            // (LAKE_MANAGED_AGENTS) in every process mode.
            crate::domain::data_plane::managed_plane_id()
        } else {
            tenancy::placement(&self.core, &account, data_plane_id).await?
        };
        let mut uow = self.core.begin(p.tenant).await?;
        tenancy::check_workspace_quota(&self.core, &account, uow.as_mut()).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let id = self.core.new_id();
        let deployment_name = match requested {
            Some(d) => d,
            None => default_deployment_name(name.as_str(), id),
        };
        let ws = Workspace {
            id,
            name: name.to_string(),
            deployment_name: deployment_name.into_string(),
            created_at: self.core.now(),
            created_by: p.name.clone(),
            data_plane_id: Some(plane),
        };
        uow.workspaces().insert(&ws).await?;
        // The creator is always a user: RelationTuple::grant writes user:<id>.
        let creator = lake_kernel::domain::tuple::user(&p.name);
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

/// The default deployment name of workspace `name`; the suffix comes from
/// the random bytes of its id (the low bytes in UUID v4 and v7 alike).
pub(super) fn default_deployment_name(name: &str, random: Uuid) -> DeploymentName {
    DeploymentName::default_for(name, &random.as_bytes()[10..])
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
