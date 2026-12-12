//! SCIM 2.0 subset for groups (RFC 7643/7644) under /2.0/preview/scim/v2,
//! the path Databricks uses. Members are principal names (`value`); roles
//! hold account_admin (`roles`).

mod patch;
pub mod roles;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::AppState;
use super::auth::Caller;
use super::error::ScimError;
use crate::application::identity::{AdminSet, AdminTarget};
use crate::domain::Group;
use crate::domain::account_admin::AccountAdmin;
use lake_kernel::application::AppError;

pub const GROUP_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";
pub const LIST_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";

#[derive(Deserialize, Default)]
pub struct ListQuery {
    pub filter: Option<String>,
    #[serde(rename = "startIndex")]
    pub start_index: Option<usize>,
    pub count: Option<usize>,
}

#[derive(Deserialize)]
pub struct MemberRef {
    pub value: String,
}

#[derive(Deserialize)]
pub struct CreateGroupRequest {
    #[serde(rename = "displayName")]
    pub display_name: String,
    #[serde(default)]
    pub members: Vec<MemberRef>,
}

#[derive(Serialize)]
pub struct ListResponse {
    pub schemas: [&'static str; 1],
    #[serde(rename = "totalResults")]
    pub total_results: usize,
    #[serde(rename = "startIndex")]
    pub start_index: usize,
    #[serde(rename = "itemsPerPage")]
    pub items_per_page: usize,
    #[serde(rename = "Resources")]
    pub resources: Vec<Value>,
}

/// The SCIM Group resource.
pub fn resource(g: &Group, admins: &AdminSet) -> Value {
    let members: Vec<Value> = g
        .members
        .iter()
        .map(|m| json!({ "value": m, "display": m }))
        .collect();
    json!({
        "schemas": [GROUP_SCHEMA],
        "id": g.id.to_string(),
        "displayName": g.display_name,
        "members": members,
        "roles": roles::roles_json(admins.holds(&AccountAdmin::group(g.id))),
        "meta": {
            "resourceType": "Group",
            "created": g.created_at.to_rfc3339(),
            "location": format!("/api/2.0/preview/scim/v2/Groups/{}", g.id),
        },
    })
}

/// Only `displayName eq "<name>"` is supported.
fn display_name_filter(filter: Option<&str>) -> Result<Option<String>, ScimError> {
    let Some(f) = filter.map(str::trim).filter(|f| !f.is_empty()) else {
        return Ok(None);
    };
    let mut parts = f.splitn(3, ' ');
    let (attr, op, value) = (parts.next(), parts.next(), parts.next());
    match (attr, op, value) {
        (Some(a), Some(o), Some(v))
            if a.eq_ignore_ascii_case("displayName") && o.eq_ignore_ascii_case("eq") =>
        {
            Ok(Some(v.trim().trim_matches('"').to_string()))
        }
        _ => Err(ScimError(AppError::invalid(format!(
            "unsupported filter {f:?}: only displayName eq \"<name>\""
        )))),
    }
}

pub async fn list_groups(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<ListQuery>,
) -> Result<Json<ListResponse>, ScimError> {
    let name = display_name_filter(q.filter.as_deref())?;
    let all = s.services.groups.list(&p, name.as_deref()).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    let start = q.start_index.unwrap_or(1).max(1);
    let page: Vec<Value> = all
        .iter()
        .skip(start - 1)
        .take(q.count.unwrap_or(usize::MAX))
        .map(|g| resource(g, &admins))
        .collect();
    Ok(Json(ListResponse {
        schemas: [LIST_SCHEMA],
        total_results: all.len(),
        start_index: start,
        items_per_page: page.len(),
        resources: page,
    }))
}

pub async fn create_group(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateGroupRequest>,
) -> Result<(StatusCode, Json<Value>), ScimError> {
    let members = b.members.into_iter().map(|m| m.value).collect();
    let g = s
        .services
        .groups
        .create(&p, &b.display_name, members)
        .await?;
    let admins = s.services.identity.admin_set(&p).await?;
    Ok((StatusCode::CREATED, Json(resource(&g, &admins))))
}

pub async fn get_group(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, ScimError> {
    let g = s.services.groups.get(&p, &id).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    Ok(Json(resource(&g, &admins)))
}

pub async fn patch_group(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<patch::PatchRequest>,
) -> Result<Json<Value>, ScimError> {
    let changes = patch::changes(&b)?;
    let role = roles::role_change(
        b.operations
            .iter()
            .map(|o| (o.op.as_str(), o.path.as_deref(), &o.value)),
    )?;
    // Membership first, then the role (as patchUser).
    if !changes.is_empty() || role.is_none() {
        s.services.groups.patch(&p, &id, changes).await?;
    }
    if let Some(admin) = role {
        let target = AdminTarget::Group(&id);
        s.services
            .identity
            .set_account_admin(&p, target, admin)
            .await?;
    }
    let g = s.services.groups.get(&p, &id).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    Ok(Json(resource(&g, &admins)))
}

pub async fn delete_group(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, ScimError> {
    s.services.groups.delete(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
