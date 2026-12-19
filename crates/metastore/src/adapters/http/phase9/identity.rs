//! SCIM Users and ServicePrincipals, client secrets, the OAuth token
//! endpoint, rule sets and personal access tokens.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Form, Json};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::{ScimError, UcError};
use super::super::scim::roles::{is_roles_path, role_change, roles_json};
use super::super::scim::{LIST_SCHEMA, ListQuery};
use crate::application::identity::{AdminSet, AdminTarget, RuleSet, UserChange};
use crate::domain::account_admin::AccountAdmin;
use crate::domain::identity::{ClientSecret, PersonalToken, ScimUser, ServicePrincipal};
use lake_kernel::application::AppError;

const USER_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
const SP_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:ServicePrincipal";

type Scim<T> = Result<Json<T>, ScimError>;
type Uc<T> = Result<Json<T>, UcError>;

fn user_json(u: &ScimUser, admins: &AdminSet) -> Value {
    let admin = admins.holds(&AccountAdmin::user(&u.user_name));
    json!({
        "schemas": [USER_SCHEMA],
        "id": u.id.to_string(),
        "userName": u.user_name,
        "displayName": u.display_name,
        "emails": emails_json(u.email.as_deref()),
        "active": u.active,
        "roles": roles_json(admin),
    })
}

/// SCIM `emails`: the stored email as the primary one (migration 0036).
fn emails_json(email: Option<&str>) -> Value {
    match email {
        Some(e) => json!([{ "value": e, "primary": true }]),
        None => json!([]),
    }
}

/// The primary (else the first) address of a SCIM `emails` value.
fn primary_email(value: &Value) -> Option<String> {
    let all = value.as_array()?;
    all.iter()
        .find(|e| e["primary"].as_bool() == Some(true))
        .or_else(|| all.first())
        .and_then(|e| e["value"].as_str())
        .map(str::to_string)
}

fn sp_json(sp: &ServicePrincipal, admins: &AdminSet) -> Value {
    let admin = admins.holds(&AccountAdmin::service_principal(sp.application_id));
    json!({
        "schemas": [SP_SCHEMA],
        "id": sp.id.to_string(),
        "applicationId": sp.application_id.to_string(),
        "displayName": sp.display_name,
        "active": sp.active,
        "roles": roles_json(admin),
    })
}

fn list_json(all: Vec<Value>, q: &ListQuery) -> Value {
    let start = q.start_index.unwrap_or(1).max(1);
    let total = all.len();
    let page: Vec<Value> = all
        .into_iter()
        .skip(start - 1)
        .take(q.count.unwrap_or(usize::MAX))
        .collect();
    json!({
        "schemas": [LIST_SCHEMA],
        "totalResults": total,
        "startIndex": start,
        "itemsPerPage": page.len(),
        "Resources": page,
    })
}

/// `userName eq "<name>"` (the one filter served), or none.
fn name_filter(filter: Option<&str>) -> Result<Option<String>, ScimError> {
    let Some(f) = filter.map(str::trim).filter(|f| !f.is_empty()) else {
        return Ok(None);
    };
    let value = ["userName eq ", "displayName eq ", "applicationId eq "]
        .iter()
        .find_map(|p| f.strip_prefix(p))
        .map(|v| v.trim().trim_matches('"').to_string());
    value.map(Some).ok_or_else(|| {
        ScimError(AppError::invalid(
            "only `userName eq \"...\"`, `displayName eq` or `applicationId eq` filters are supported",
        ))
    })
}

/// A SCIM resource body (createUser / createServicePrincipal).
#[derive(Deserialize, Default)]
pub struct ResourceBody {
    #[serde(rename = "userName", default)]
    user_name: Option<String>,
    #[serde(rename = "displayName", default)]
    display_name: Option<String>,
    #[serde(rename = "applicationId", default)]
    application_id: Option<Uuid>,
    #[serde(default)]
    active: Option<bool>,
    /// SCIM `emails` (users only): the primary address is kept.
    #[serde(default)]
    emails: Option<Value>,
}

/// ScimPatchOp: replace/add of displayName and active, by path or value;
/// add/replace/remove of roles (account_admin, scim::roles).
#[derive(Deserialize)]
pub struct PatchOp {
    #[serde(rename = "Operations", default)]
    operations: Vec<PatchItem>,
}

#[derive(Deserialize)]
pub struct PatchItem {
    op: String,
    path: Option<String>,
    #[serde(default)]
    value: Value,
}

/// The patch's account_admin change, if any (scim::roles).
fn patch_roles(b: &PatchOp) -> Result<Option<bool>, ScimError> {
    role_change(
        b.operations
            .iter()
            .map(|o| (o.op.as_str(), o.path.as_deref(), &o.value)),
    )
}

fn patch_change(b: &PatchOp) -> Result<UserChange, ScimError> {
    let mut c = UserChange::default();
    let bad = |m: String| ScimError(AppError::invalid(m));
    for item in &b.operations {
        if item.path.as_deref().is_some_and(is_roles_path) {
            continue;
        }
        if !matches!(item.op.to_ascii_lowercase().as_str(), "add" | "replace") {
            return Err(bad(format!(
                "op {} is not supported on this resource",
                item.op
            )));
        }
        let pairs: Vec<(String, Value)> = match &item.path {
            Some(p) => vec![(p.clone(), item.value.clone())],
            None => item
                .value
                .as_object()
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default(),
        };
        for (path, value) in pairs {
            match path.as_str() {
                "roles" => {}
                "displayName" => c.display_name = value.as_str().map(str::to_string),
                "active" => c.active = value.as_bool(),
                "userName" => c.user_name = value.as_str().map(str::to_string),
                "emails" => c.email = Some(primary_email(&value).unwrap_or_default()),
                other => return Err(bad(format!("path {other} cannot be changed"))),
            }
        }
    }
    Ok(c)
}

pub async fn list_users(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<ListQuery>,
) -> Scim<Value> {
    let name = name_filter(q.filter.as_deref())?;
    let all = s.services.identity.list_users(&p, name.as_deref()).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    let items = all.iter().map(|u| user_json(u, &admins)).collect();
    Ok(Json(list_json(items, &q)))
}

pub async fn create_user(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<ResourceBody>,
) -> Result<(StatusCode, Json<Value>), ScimError> {
    let req = UserChange {
        user_name: b.user_name,
        display_name: b.display_name,
        active: b.active,
        email: b.emails.as_ref().and_then(primary_email),
    };
    let u = s.services.identity.create_user(&p, req).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    Ok((StatusCode::CREATED, Json(user_json(&u, &admins))))
}

pub async fn get_user(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Scim<Value> {
    let u = s.services.identity.get_user(&p, &id).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    Ok(Json(user_json(&u, &admins)))
}

fn has_fields(c: &UserChange) -> bool {
    c.user_name.is_some() || c.display_name.is_some() || c.active.is_some() || c.email.is_some()
}

/// Fields first, then the role: a caller may drop its own account_admin
/// role in the same request (it would fail the fields' check after). A
/// role refusal (the last account admin) leaves the fields changed.
pub async fn patch_user(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<PatchOp>,
) -> Scim<Value> {
    let (change, role) = (patch_change(&b)?, patch_roles(&b)?);
    let identity = &s.services.identity;
    if has_fields(&change) || role.is_none() {
        identity.patch_user(&p, &id, change).await?;
    }
    if let Some(admin) = role {
        let target = AdminTarget::User(&id);
        identity.set_account_admin(&p, target, admin).await?;
    }
    let u = identity.get_user(&p, &id).await?;
    let admins = identity.admin_set(&p).await?;
    Ok(Json(user_json(&u, &admins)))
}

pub async fn delete_user(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, ScimError> {
    s.services.identity.delete_user(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_sps(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<ListQuery>,
) -> Scim<Value> {
    let name = name_filter(q.filter.as_deref())?;
    let all = s.services.identity.list_sps(&p).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    let all: Vec<Value> = all
        .iter()
        .filter(|sp| {
            name.as_deref()
                .is_none_or(|n| sp.display_name == n || sp.application_id.to_string() == n)
        })
        .map(|sp| sp_json(sp, &admins))
        .collect();
    Ok(Json(list_json(all, &q)))
}

pub async fn create_sp(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<ResourceBody>,
) -> Result<(StatusCode, Json<Value>), ScimError> {
    let name = b.display_name.unwrap_or_default();
    let sp = s
        .services
        .identity
        .create_sp(&p, &name, b.application_id)
        .await?;
    let admins = s.services.identity.admin_set(&p).await?;
    Ok((StatusCode::CREATED, Json(sp_json(&sp, &admins))))
}

pub async fn get_sp(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Scim<Value> {
    let sp = s.services.identity.get_sp(&p, &id).await?;
    let admins = s.services.identity.admin_set(&p).await?;
    Ok(Json(sp_json(&sp, &admins)))
}

pub async fn patch_sp(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<PatchOp>,
) -> Scim<Value> {
    let c = patch_change(&b)?;
    if c.user_name.is_some() {
        return Err(ScimError(AppError::invalid(
            "a service principal has no userName",
        )));
    }
    let (identity, role) = (&s.services.identity, patch_roles(&b)?);
    if has_fields(&c) || role.is_none() {
        identity.patch_sp(&p, &id, c.display_name, c.active).await?;
    }
    if let Some(admin) = role {
        let target = AdminTarget::ServicePrincipal(&id);
        identity.set_account_admin(&p, target, admin).await?;
    }
    let sp = identity.get_sp(&p, &id).await?;
    let admins = identity.admin_set(&p).await?;
    Ok(Json(sp_json(&sp, &admins)))
}

pub async fn delete_sp(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, ScimError> {
    s.services.identity.delete_sp(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn secret_json(sec: &ClientSecret, now: chrono::DateTime<chrono::Utc>) -> Value {
    json!({
        "id": sec.id.to_string(),
        "secret_hash": sec.hint,
        "status": if sec.expires_at > now { "ACTIVE" } else { "EXPIRED" },
        "create_time": sec.created_at.timestamp_millis(),
        "expire_time": sec.expires_at.timestamp_millis(),
    })
}

pub async fn list_secrets(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Uc<Value> {
    let all = s.services.identity.list_secrets(&p, &id).await?;
    let now = chrono::Utc::now();
    let items: Vec<Value> = all.iter().map(|x| secret_json(x, now)).collect();
    Ok(Json(json!({ "secrets": items })))
}

pub async fn create_secret(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Uc<Value> {
    let created = s.services.identity.create_secret(&p, &id).await?;
    let mut v = secret_json(&created.secret, chrono::Utc::now());
    v["secret"] = Value::String(created.value);
    Ok(Json(v))
}

pub async fn delete_secret(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((id, secret)): Path<(String, String)>,
) -> Result<StatusCode, UcError> {
    s.services.identity.delete_secret(&p, &id, &secret).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct TokenForm {
    grant_type: String,
    client_id: String,
    client_secret: String,
    /// `workspace:<id>` picks the workspace the token acts in.
    #[serde(default)]
    scope: Option<String>,
}

/// issueOAuthToken: no bearer; the client authenticates with its secret.
pub async fn issue_token(State(s): State<AppState>, Form(f): Form<TokenForm>) -> Uc<Value> {
    if f.grant_type != "client_credentials" {
        return Err(UcError(AppError::invalid(
            "INVALID_PARAMETER_VALUE: grant_type must be client_credentials",
        )));
    }
    let ws = f
        .scope
        .as_deref()
        .and_then(|sc| {
            sc.split_whitespace()
                .find_map(|x| x.strip_prefix("workspace:"))
        })
        .and_then(|w| Uuid::parse_str(w).ok());
    let t = s
        .services
        .identity
        .issue_token(&f.client_id, &f.client_secret, ws)
        .await?;
    Ok(Json(json!({
        "access_token": t.access_token,
        "token_type": "Bearer",
        "expires_in": t.expires_in,
    })))
}

fn rule_set_json(r: &RuleSet) -> Value {
    let rules: Vec<Value> = r
        .grant_rules
        .iter()
        .map(|(role, ps)| json!({ "role": role, "principals": ps }))
        .collect();
    json!({ "name": r.name, "etag": r.etag, "grant_rules": rules })
}

#[derive(Deserialize)]
pub struct RuleSetQuery {
    name: String,
}

#[derive(Deserialize)]
pub struct GrantRule {
    role: String,
    #[serde(default)]
    principals: Vec<String>,
}

#[derive(Deserialize)]
pub struct RuleSetBody {
    name: String,
    etag: String,
    #[serde(default)]
    grant_rules: Vec<GrantRule>,
}

pub async fn get_rule_set(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<RuleSetQuery>,
) -> Uc<Value> {
    let r = s.services.identity.get_rule_set(&p, &q.name).await?;
    Ok(Json(rule_set_json(&r)))
}

pub async fn update_rule_set(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<RuleSetBody>,
) -> Uc<Value> {
    let req = RuleSet {
        name: b.name,
        etag: b.etag,
        grant_rules: b
            .grant_rules
            .into_iter()
            .map(|g| (g.role, g.principals))
            .collect(),
    };
    let r = s.services.identity.update_rule_set(&p, req).await?;
    Ok(Json(rule_set_json(&r)))
}

fn token_json(t: &PersonalToken) -> Value {
    json!({
        "id": t.id.to_string(),
        "comment": t.comment,
        "owner": t.owner,
        "created_at": t.created_at.timestamp_millis(),
        "expires_at": t.expires_at.map(|e| e.timestamp_millis()),
    })
}

#[derive(Deserialize, Default)]
pub struct TokenBody {
    #[serde(default)]
    comment: Option<String>,
    #[serde(default)]
    lifetime_seconds: Option<i64>,
}

pub async fn list_tokens(State(s): State<AppState>, Caller(p): Caller) -> Uc<Value> {
    let all = s.services.identity.list_tokens(&p).await?;
    Ok(Json(
        json!({ "tokens": all.iter().map(token_json).collect::<Vec<_>>() }),
    ))
}

pub async fn create_token(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<TokenBody>,
) -> Uc<Value> {
    let created = s
        .services
        .identity
        .create_token(&p, b.comment, b.lifetime_seconds)
        .await?;
    let mut v = token_json(&created.token);
    v["token_value"] = Value::String(created.value);
    Ok(Json(v))
}

pub async fn revoke_token(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.identity.revoke_token(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
