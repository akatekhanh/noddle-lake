//! Workspace assignments, the permissions API, compute policies and secret
//! scopes.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use crate::application::wsobjects::ObjectPermissions;
use crate::domain::identity::{Assignment, Entitlements, PolicyRecord, SecretScope};

type Uc<T> = Result<Json<T>, UcError>;

fn assignment_json(a: &Assignment, effective: Option<&Entitlements>) -> Value {
    let names = |l: &[crate::domain::identity::Entitlement]| -> Vec<&'static str> {
        l.iter().map(|e| e.as_str()).collect()
    };
    let mut v = json!({
        "principal": a.principal,
        "principal_type": a.principal_type,
        "entitlements": names(&a.entitlements),
    });
    if let Some(e) = effective {
        v["effective_entitlements"] = json!(names(&e.0));
    }
    v
}

pub async fn list_assignments(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Uc<Value> {
    let all = s.services.identity.list_assignments(&p, &id).await?;
    let items: Vec<Value> = all
        .iter()
        .map(|(a, e)| assignment_json(a, Some(e)))
        .collect();
    Ok(Json(json!({ "assignments": items })))
}

#[derive(Deserialize)]
pub struct AssignmentBody {
    #[serde(default)]
    entitlements: Vec<String>,
}

pub async fn set_assignment(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((id, principal)): Path<(String, String)>,
    Json(b): Json<AssignmentBody>,
) -> Uc<Value> {
    let a = s
        .services
        .identity
        .set_assignment(&p, &id, &principal, &b.entitlements)
        .await?;
    Ok(Json(assignment_json(&a, None)))
}

pub async fn delete_assignment(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((id, principal)): Path<(String, String)>,
) -> Result<StatusCode, UcError> {
    s.services
        .identity
        .delete_assignment(&p, &id, &principal)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn permissions_json(o: &ObjectPermissions) -> Value {
    let acl: Vec<Value> = o
        .entries
        .iter()
        .map(|e| {
            let levels: Vec<Value> = e
                .levels
                .iter()
                .map(|l| {
                    json!({
                        "permission_level": l.level,
                        "inherited": l.inherited,
                        "inherited_from_object": l.inherited_from,
                    })
                })
                .collect();
            json!({
                "principal": e.principal,
                "principal_type": e.principal_type,
                "all_permissions": levels,
            })
        })
        .collect();
    json!({
        "object_type": o.object_type,
        "object_id": o.object_id,
        "access_control_list": acl,
    })
}

#[derive(Deserialize)]
pub struct AclItem {
    principal: String,
    permission_level: String,
}

#[derive(Deserialize)]
pub struct AclBody {
    #[serde(default)]
    access_control_list: Vec<AclItem>,
}

fn pairs(b: AclBody) -> Vec<(String, String)> {
    b.access_control_list
        .into_iter()
        .map(|i| (i.principal, i.permission_level))
        .collect()
}

pub async fn get_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((t, id)): Path<(String, String)>,
) -> Uc<Value> {
    let o = s
        .services
        .workspace_objects
        .get_permissions(&p, &t, &id)
        .await?;
    Ok(Json(permissions_json(&o)))
}

pub async fn set_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((t, id)): Path<(String, String)>,
    Json(b): Json<AclBody>,
) -> Uc<Value> {
    let body = pairs(b);
    let o = s
        .services
        .workspace_objects
        .set_permissions(&p, &t, &id, &body)
        .await?;
    Ok(Json(permissions_json(&o)))
}

pub async fn update_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((t, id)): Path<(String, String)>,
    Json(b): Json<AclBody>,
) -> Uc<Value> {
    let body = pairs(b);
    let o = s
        .services
        .workspace_objects
        .update_permissions(&p, &t, &id, &body)
        .await?;
    Ok(Json(permissions_json(&o)))
}

pub async fn permission_levels(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((t, id)): Path<(String, String)>,
) -> Uc<Value> {
    let levels = s
        .services
        .workspace_objects
        .permission_levels(&p, &t, &id)
        .await?;
    let items: Vec<Value> = levels
        .iter()
        .map(|(l, d)| json!({ "permission_level": l, "description": d }))
        .collect();
    Ok(Json(json!({ "permission_levels": items })))
}

fn policy_json(r: &PolicyRecord) -> Value {
    json!({
        "id": r.id.to_string(),
        "name": r.name,
        "engines": r.engines,
        "sizes": r.sizes,
        "max_workers": r.max_workers,
        "allow_serverless": r.allow_serverless,
        "max_auto_stop_minutes": r.max_auto_stop_minutes,
    })
}

#[derive(Deserialize)]
pub struct PolicyBody {
    name: String,
    #[serde(default)]
    engines: Vec<String>,
    #[serde(default)]
    sizes: Vec<String>,
    #[serde(default)]
    max_workers: Option<i64>,
    #[serde(default = "yes")]
    allow_serverless: bool,
    #[serde(default)]
    max_auto_stop_minutes: Option<i64>,
}

fn yes() -> bool {
    true
}

impl From<PolicyBody> for PolicyRecord {
    fn from(b: PolicyBody) -> Self {
        PolicyRecord {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            name: b.name,
            engines: b.engines,
            sizes: b.sizes,
            max_workers: b.max_workers,
            allow_serverless: b.allow_serverless,
            max_auto_stop_minutes: b.max_auto_stop_minutes,
        }
    }
}

pub async fn list_policies(State(s): State<AppState>, Caller(p): Caller) -> Uc<Value> {
    let all = s.services.workspace_objects.list_policies(&p).await?;
    Ok(Json(
        json!({ "items": all.iter().map(policy_json).collect::<Vec<_>>() }),
    ))
}

pub async fn create_policy(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<PolicyBody>,
) -> Result<(StatusCode, Json<Value>), UcError> {
    let r = s
        .services
        .workspace_objects
        .create_policy(&p, b.into())
        .await?;
    Ok((StatusCode::CREATED, Json(policy_json(&r))))
}

pub async fn update_policy(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<PolicyBody>,
) -> Uc<Value> {
    let r = s
        .services
        .workspace_objects
        .update_policy(&p, &id, b.into())
        .await?;
    Ok(Json(policy_json(&r)))
}

pub async fn delete_policy(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.workspace_objects.delete_policy(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn scope_json(sc: &SecretScope) -> Value {
    json!({ "id": sc.id.to_string(), "name": sc.name, "created_by": sc.created_by })
}

#[derive(Deserialize)]
pub struct ScopeBody {
    name: String,
}

pub async fn list_scopes(State(s): State<AppState>, Caller(p): Caller) -> Uc<Value> {
    let all = s.services.workspace_objects.list_scopes(&p).await?;
    Ok(Json(
        json!({ "items": all.iter().map(scope_json).collect::<Vec<_>>() }),
    ))
}

pub async fn create_scope(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<ScopeBody>,
) -> Result<(StatusCode, Json<Value>), UcError> {
    let sc = s
        .services
        .workspace_objects
        .create_scope(&p, &b.name)
        .await?;
    Ok((StatusCode::CREATED, Json(scope_json(&sc))))
}

pub async fn delete_scope(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.workspace_objects.delete_scope(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_secrets(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Uc<Value> {
    let keys = s.services.workspace_objects.list_secrets(&p, &id).await?;
    let items: Vec<Value> = keys
        .iter()
        .map(|(k, at)| json!({ "key": k, "updated_at": at }))
        .collect();
    Ok(Json(json!({ "secrets": items })))
}
