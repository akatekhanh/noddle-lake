//! Console support: /api/1.0/lake/me and /api/1.0/lake/account/*.

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::Serialize;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::workspaces::{MembersList, WorkspaceDto};
use crate::application::account::{AccountWorkspace, CurrentPrincipal, DataPlanes, WorkspaceRole};
use crate::domain::{ConnectedAgent, DeploymentMode};

type Res<T> = Result<Json<T>, UcError>;

#[derive(Serialize)]
pub struct WorkspaceRoleDto {
    pub id: String,
    pub name: String,
    pub deployment_name: String,
    pub level: &'static str,
}

impl From<WorkspaceRole> for WorkspaceRoleDto {
    fn from(w: WorkspaceRole) -> Self {
        WorkspaceRoleDto {
            id: w.id.to_string(),
            name: w.name,
            deployment_name: w.deployment_name,
            level: w.level.name(),
        }
    }
}

#[derive(Serialize)]
pub struct CurrentPrincipalDto {
    pub id: String,
    pub name: String,
    pub account_admin: bool,
    pub workspace_id: String,
    pub workspaces: Vec<WorkspaceRoleDto>,
    pub groups: Vec<String>,
    pub products: Vec<&'static str>,
    pub deployment_mode: &'static str,
}

impl From<CurrentPrincipal> for CurrentPrincipalDto {
    fn from(c: CurrentPrincipal) -> Self {
        CurrentPrincipalDto {
            id: c.id.to_string(),
            name: c.name,
            account_admin: c.account_admin,
            workspace_id: c.workspace_id.to_string(),
            workspaces: c.workspaces.into_iter().map(Into::into).collect(),
            groups: c.groups,
            products: c.products.iter().map(|p| p.as_str()).collect(),
            deployment_mode: c.deployment_mode.as_str(),
        }
    }
}

#[derive(Serialize)]
pub struct AccountWorkspaceDto {
    #[serde(flatten)]
    pub workspace: WorkspaceDto,
    pub member_count: usize,
    pub admin_count: usize,
}

impl From<AccountWorkspace> for AccountWorkspaceDto {
    fn from(a: AccountWorkspace) -> Self {
        AccountWorkspaceDto {
            workspace: a.workspace.into(),
            member_count: a.member_count,
            admin_count: a.admin_count,
        }
    }
}

#[derive(Serialize)]
pub struct AccountWorkspacesDto {
    pub workspaces: Vec<AccountWorkspaceDto>,
}

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

#[derive(Serialize)]
pub struct AgentDto {
    pub agent_id: String,
    pub version: String,
    pub capabilities: Vec<String>,
    pub connected_at: i64,
    pub last_heartbeat_at: Option<i64>,
    pub free_slots: u32,
    pub running_jobs: u32,
}

impl From<ConnectedAgent> for AgentDto {
    fn from(a: ConnectedAgent) -> Self {
        AgentDto {
            agent_id: a.agent_id,
            version: a.version,
            capabilities: a.capabilities,
            connected_at: ms(a.connected_at),
            last_heartbeat_at: a.last_heartbeat_at.map(ms),
            free_slots: a.free_slots,
            running_jobs: a.running_jobs,
        }
    }
}

#[derive(Serialize)]
pub struct DataPlanesDto {
    pub deployment_mode: &'static str,
    pub agents: Vec<AgentDto>,
}

impl From<DataPlanes> for DataPlanesDto {
    fn from(d: DataPlanes) -> Self {
        DataPlanesDto {
            // getDataPlanes knows saas and hybrid; a byoc deployment runs
            // its own account as saas does.
            deployment_mode: match d.deployment_mode {
                DeploymentMode::Hybrid => "hybrid",
                DeploymentMode::Saas | DeploymentMode::Byoc => "saas",
            },
            agents: d.agents.into_iter().map(Into::into).collect(),
        }
    }
}

pub async fn me(State(s): State<AppState>, Caller(p): Caller) -> Res<CurrentPrincipalDto> {
    Ok(Json(s.services.account.me(&p).await?.into()))
}

pub async fn list_account_workspaces(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Res<AccountWorkspacesDto> {
    let items = s.services.account.workspaces(&p).await?;
    Ok(Json(AccountWorkspacesDto {
        workspaces: items.into_iter().map(Into::into).collect(),
    }))
}

pub async fn list_account_workspace_members(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Res<MembersList> {
    Ok(Json(s.services.account.members(&p, &id).await?.into()))
}

pub async fn data_planes(State(s): State<AppState>, Caller(p): Caller) -> Res<DataPlanesDto> {
    Ok(Json(s.services.account.data_planes(&p).await?.into()))
}
