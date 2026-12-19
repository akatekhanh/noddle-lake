//! Console support at account level: who the caller is, every workspace of
//! the account and its members, and the data planes (architecture.yaml#web_app.consoles).
//! Roles come from the authorization store and group membership from the
//! directory - never from token claims (identity.rules, P-AUTHZ-03).

use std::sync::Arc;

use uuid::Uuid;

use super::Core;
use super::tenancy::{self, data_planes::serving_identities};
use super::workspaces::{self, MAX_WORKSPACES, WorkspaceMember};
use crate::domain::{ConnectedAgent, DeploymentMode, Product, Workspace};
use crate::ports::UnitOfWork;
use lake_kernel::application::AppResult;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::domain::{AdminLevel, AuthzKind, Principal};

/// The caller as getCurrentPrincipal describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentPrincipal {
    pub id: Uuid,
    pub name: String,
    pub account_admin: bool,
    /// The workspace this call came from.
    pub workspace_id: Uuid,
    /// Workspaces the caller is a MEMBER of, by name.
    pub workspaces: Vec<WorkspaceRole>,
    /// Groups the caller belongs to, directly or nested, by name.
    pub groups: Vec<String>,
    /// Phase 5: products enabled for the caller's account.
    pub products: Vec<Product>,
    /// Phase 5: the caller's account mode.
    pub deployment_mode: DeploymentMode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRole {
    pub id: Uuid,
    pub name: String,
    /// The workspace host's label (web_app.hosts), so the console can link
    /// to `<deployment_name>.<domain>` without another call.
    pub deployment_name: String,
    /// MEMBER or WORKSPACE_ADMIN.
    pub level: AdminLevel,
}

/// A workspace with its explicit member rows counted.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountWorkspace {
    pub workspace: Workspace,
    /// Distinct principals with any role.
    pub member_count: usize,
    pub admin_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPlanes {
    pub deployment_mode: DeploymentMode,
    pub agents: Vec<ConnectedAgent>,
}

#[derive(Clone)]
pub struct AccountService {
    core: Arc<Core>,
}

impl AccountService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        AccountService { core }
    }

    pub async fn me(&self, p: &Principal) -> AppResult<CurrentPrincipal> {
        let g = self.core.guard("getCurrentPrincipal", p).await?;
        g.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let workspaces = all_workspaces(uow.as_mut()).await?;
        let groups = groups_of(uow.as_mut(), &p.name).await?;
        // The checks below may wait on the authorization store: no
        // transaction stays open (idle) meanwhile.
        drop(uow);
        let (account_admin, roles) = roles_of(&g, &workspaces).await?;
        let account = tenancy::load(&self.core, p.tenant.account_id).await?;
        Ok(CurrentPrincipal {
            products: account.products,
            deployment_mode: account.mode,
            id: p.id(),
            name: p.name.clone(),
            account_admin,
            workspace_id: p.tenant.workspace_id,
            workspaces: roles,
            groups,
        })
    }

    /// Every workspace of the account; ACCOUNT_ADMIN only.
    pub async fn workspaces(&self, p: &Principal) -> AppResult<Vec<AccountWorkspace>> {
        let g = self.core.guard("listAccountWorkspaces", p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let workspaces = all_workspaces(uow.as_mut()).await?;
        let mut out = Vec::with_capacity(workspaces.len());
        for workspace in workspaces {
            let rows = uow.workspaces().members(workspace.id).await?;
            let mut principals: Vec<&str> = rows.iter().map(|(p, _)| p.as_str()).collect();
            principals.dedup();
            let admin_count = rows
                .iter()
                .filter(|(_, r)| *r == AdminLevel::WorkspaceAdmin)
                .count();
            out.push(AccountWorkspace {
                member_count: principals.len(),
                admin_count,
                workspace,
            });
        }
        Ok(out)
    }

    /// Members of any workspace; ACCOUNT_ADMIN only. An account admin is not
    /// a member of every workspace (admin_scopes), so this is the account
    /// view of listWorkspaceMembers.
    pub async fn members(&self, p: &Principal, id: &str) -> AppResult<Vec<WorkspaceMember>> {
        let g = self.core.guard("listAccountWorkspaceMembers", p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ws = workspaces::load(uow.as_mut(), id).await?;
        workspaces::member_list(uow.as_mut(), ws.id).await
    }

    /// The deployment mode and the connected agents; ACCOUNT_ADMIN only.
    pub async fn data_planes(&self, p: &Principal) -> AppResult<DataPlanes> {
        let g = self.core.guard("getDataPlanes", p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        // Only the agents of the planes that serve this account (R-11).
        let account = tenancy::load(&self.core, p.tenant.account_id).await?;
        let serving = serving_identities(&self.core, &account).await?;
        let agents = self
            .core
            .deps
            .agents
            .connected()
            .into_iter()
            .filter(|a| serving.contains(&a.agent_id))
            .collect();
        Ok(DataPlanes {
            deployment_mode: account.mode,
            agents,
        })
    }
}

/// Every workspace, ordered by name (an account has at most MAX_WORKSPACES).
pub(super) async fn all_workspaces(uow: &mut dyn UnitOfWork) -> AppResult<Vec<Workspace>> {
    let mut out: Vec<Workspace> = Vec::new();
    loop {
        let after = out.last().map(|w| w.name.clone());
        let batch = uow
            .workspaces()
            .list(after.as_deref(), MAX_WORKSPACES)
            .await?;
        let done = batch.len() < MAX_WORKSPACES;
        out.extend(batch);
        if done {
            return Ok(out);
        }
    }
}

/// ACCOUNT_ADMIN, and the caller's level in each workspace it is a MEMBER of.
async fn roles_of(
    g: &Guard<'_>,
    workspaces: &[Workspace],
) -> AppResult<(bool, Vec<WorkspaceRole>)> {
    let p = g.principal();
    let mut questions = vec![Question::new(
        AdminLevel::AccountAdmin.check_relation(),
        AuthzKind::Account,
        p.tenant.account_id,
    )];
    for w in workspaces {
        for level in [AdminLevel::Member, AdminLevel::WorkspaceAdmin] {
            questions.push(Question::new(
                level.check_relation(),
                AuthzKind::Workspace,
                w.id,
            ));
        }
    }
    let answers = g.explain(&p.name, &questions).await?;
    let account_admin = answers.first().copied().unwrap_or(false);
    let roles = workspaces
        .iter()
        .zip(answers.get(1..).unwrap_or_default().chunks(2))
        .filter(|(_, a)| a.first().copied().unwrap_or(false))
        .map(|(w, a)| WorkspaceRole {
            id: w.id,
            name: w.name.clone(),
            deployment_name: w.deployment_name.clone(),
            level: if a.get(1).copied().unwrap_or(false) {
                AdminLevel::WorkspaceAdmin
            } else {
                AdminLevel::Member
            },
        })
        .collect();
    Ok((account_admin, roles))
}

/// Groups `principal` belongs to, directly or through nested groups.
async fn groups_of(uow: &mut dyn UnitOfWork, principal: &str) -> AppResult<Vec<String>> {
    let mut out = Vec::new();
    for group in uow.groups().list(None).await? {
        if uow.directory().is_member(principal, group.id).await? {
            out.push(group.display_name);
        }
    }
    Ok(out)
}
