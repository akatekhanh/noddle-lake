//! /api/1.0/lake/workspaces: workspaces and members (admin_scopes).

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::super::uc::dto::{PageQuery, UpdatePermissions};
use crate::application::workspaces::WorkspaceMember;
use crate::domain::Workspace;
use lake_kernel::application::PageRequest;

#[derive(Deserialize)]
pub struct CreateWorkspaceRequest {
    pub name: String,
    /// DNS label of the workspace host (web_app.hosts); default rule when absent.
    pub deployment_name: Option<String>,
    /// Phase 5: required in hybrid accounts, absent elsewhere.
    pub data_plane_id: Option<String>,
}

#[derive(Serialize)]
pub struct WorkspaceDto {
    pub id: String,
    pub name: String,
    pub deployment_name: String,
    pub created_at: i64,
    pub created_by: String,
    /// Phase 5: the data plane the workspace runs on.
    pub data_plane_id: Option<String>,
}

impl From<Workspace> for WorkspaceDto {
    fn from(w: Workspace) -> Self {
        WorkspaceDto {
            id: w.id.to_string(),
            name: w.name,
            deployment_name: w.deployment_name,
            created_at: w.created_at.timestamp_millis(),
            created_by: w.created_by,
            data_plane_id: w.data_plane_id.map(|d| d.to_string()),
        }
    }
}

#[derive(Serialize)]
pub struct ListWorkspacesResponse {
    pub workspaces: Vec<WorkspaceDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Serialize)]
pub struct MemberDto {
    pub principal: String,
    pub roles: Vec<&'static str>,
}

#[derive(Serialize)]
pub struct MembersList {
    pub members: Vec<MemberDto>,
}

impl From<Vec<WorkspaceMember>> for MembersList {
    fn from(v: Vec<WorkspaceMember>) -> Self {
        MembersList {
            members: v
                .into_iter()
                .map(|m| MemberDto {
                    principal: m.principal,
                    roles: m.roles.iter().map(|r| r.name()).collect(),
                })
                .collect(),
        }
    }
}

pub async fn create_workspace(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateWorkspaceRequest>,
) -> Result<Json<WorkspaceDto>, UcError> {
    Ok(Json(
        s.services
            .workspaces
            .create_named(
                &p,
                &b.name,
                b.deployment_name.as_deref(),
                b.data_plane_id.as_deref(),
            )
            .await?
            .into(),
    ))
}

pub async fn list_workspaces(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListWorkspacesResponse>, UcError> {
    let page = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (items, next) = s.services.workspaces.list(&p, page).await?;
    Ok(Json(ListWorkspacesResponse {
        workspaces: items.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn get_workspace(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<WorkspaceDto>, UcError> {
    Ok(Json(s.services.workspaces.get(&p, &id).await?.into()))
}

pub async fn list_members(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<MembersList>, UcError> {
    Ok(Json(s.services.workspaces.members(&p, &id).await?.into()))
}

/// Body: `{"changes": [{"principal", "add": [roles], "remove": [roles]}]}`.
pub async fn update_members(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdatePermissions>,
) -> Result<Json<MembersList>, UcError> {
    let members = s
        .services
        .workspaces
        .update_members(&p, &id, b.into_changes())
        .await?;
    Ok(Json(members.into()))
}
