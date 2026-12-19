//! UC surface of the phase-9 securables (AC-UC-01): one generic handler set
//! per operation, instantiated per type through a const type code.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::dto::PageQuery;
use super::page;
use lake_catalog::application::browse::Browsed;
use lake_catalog::application::objects::{NewObject, NewVersion, ObjectUpdate, SpecRequest};
use lake_catalog::domain::agent::AgentConfig;
use lake_catalog::domain::objects::FunctionParam;
use lake_catalog::domain::{ModelVersion, ObjectSpec, SecurableKind, UcObject};
use lake_kernel::application::AppError;
use lake_kernel::domain::Principal;
use uuid::Uuid;

type Res<T> = Result<Json<T>, UcError>;

pub const VOLUME: u8 = 0;
pub const FUNCTION: u8 = 1;
pub const MODEL: u8 = 2;
pub const STORAGE_CREDENTIAL: u8 = 3;
pub const EXTERNAL_LOCATION: u8 = 4;
pub const CONNECTION: u8 = 5;
pub const SERVICE_CREDENTIAL: u8 = 6;

fn kind(code: u8) -> SecurableKind {
    match code {
        VOLUME => SecurableKind::Volume,
        FUNCTION => SecurableKind::Function,
        MODEL => SecurableKind::RegisteredModel,
        STORAGE_CREDENTIAL => SecurableKind::StorageCredential,
        EXTERNAL_LOCATION => SecurableKind::ExternalLocation,
        CONNECTION => SecurableKind::Connection,
        _ => SecurableKind::ServiceCredential,
    }
}

/// The list response's array key (openapi list* responses).
fn list_key(code: u8) -> &'static str {
    match code {
        VOLUME => "volumes",
        FUNCTION => "functions",
        MODEL => "models",
        STORAGE_CREDENTIAL => "storage_credentials",
        EXTERNAL_LOCATION => "external_locations",
        CONNECTION => "connections",
        _ => "credentials",
    }
}

fn spec_json(spec: &ObjectSpec) -> Value {
    match spec {
        ObjectSpec::Volume {
            volume_type,
            storage_location,
        } => json!({ "volume_type": volume_type, "storage_location": storage_location }),
        ObjectSpec::Function {
            input_params,
            data_type,
            routine_definition,
        } => json!({
            "input_params": input_params.iter().map(|p| json!({"name": p.name, "type_text": p.type_text})).collect::<Vec<_>>(),
            "data_type": data_type,
            "routine_body": "SQL",
            "routine_definition": routine_definition,
        }),
        ObjectSpec::RegisteredModel {
            storage_location,
            aliases,
        } => json!({
            "storage_location": storage_location,
            "aliases": aliases.iter().map(|(a, v)| json!({"alias_name": a, "version_num": v})).collect::<Vec<_>>(),
        }),
        // The access key id is never returned (CreateStorageCredential).
        ObjectSpec::StorageCredential {
            kind,
            role_arn,
            read_only,
            ..
        } => {
            json!({ "kind": kind, "role_arn": role_arn, "read_only": read_only, "used_for_managed_storage": false })
        }
        ObjectSpec::ExternalLocation {
            url,
            credential_name,
            read_only,
            ..
        } => json!({ "url": url, "credential_name": credential_name, "read_only": read_only }),
        ObjectSpec::Connection {
            connection_type,
            options,
        } => json!({ "connection_type": connection_type, "options": options }),
        ObjectSpec::ServiceCredential { role_arn } => {
            json!({ "purpose": "SERVICE", "role_arn": role_arn })
        }
        // Phase 17 (P17c): no routine_definition, so nothing runs it as SQL.
        ObjectSpec::FeatureSpec { lookups, functions } => json!({
            "input_params": [],
            "data_type": "FEATURE_SPEC",
            "routine_body": "EXTERNAL",
            "external_language": "FEATURE_SPEC",
            "feature_spec": { "lookups": lookups, "functions": functions },
        }),
    }
}

/// The openapi shape of an object (UcObjectBase plus its type's fields)
/// its creator or manager sees (create, update): never browse-only.
pub fn object_json(o: &UcObject) -> Value {
    browsed_json(o, false)
}

/// The openapi shape of an object read by a caller, with browse_only as the
/// application layer computed it (lake_catalog::application::browse).
fn browsed_json(o: &UcObject, browse_only: bool) -> Value {
    let mut v = json!({
        "name": o.name,
        "full_name": o.full_name(),
        "owner": o.audit.owner,
        "comment": o.comment,
        "created_at": o.audit.created_at.timestamp_millis(),
        "created_by": o.audit.created_by,
        "updated_at": o.audit.updated_at.map(|t| t.timestamp_millis()),
        "browse_only": browse_only,
    });
    if let (Some(c), Some(s)) = (&o.parent.catalog_name, &o.parent.schema_name) {
        v["catalog_name"] = json!(c);
        v["schema_name"] = json!(s);
    }
    if let (Value::Object(base), Value::Object(own)) = (&mut v, spec_json(&o.spec)) {
        base.extend(own);
    }
    v
}

fn version_json(model: &str, v: &ModelVersion) -> Value {
    json!({
        "model_name": model,
        "version": v.version,
        "status": v.status,
        "source": v.source,
        "storage_location": v.storage_location,
        "run_id": v.run_id,
        "comment": v.comment,
        "created_at": v.created_at.timestamp_millis(),
        "created_by": v.created_by,
        "kind": v.kind(),
        "agent": v.agent,
    })
}

pub async fn list<const K: u8>(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Res<Value> {
    let at = (q.catalog_name.as_deref(), q.schema_name.as_deref());
    let svc = &s.services.objects;
    let (items, next) = svc.list_browsed(&p, kind(K), at, page(&q)).await?;
    let items = if K == CONNECTION {
        with_secret_options(&s, &p, &items).await?
    } else {
        items
            .iter()
            .map(|b| browsed_json(&b.item, b.browse_only))
            .collect()
    };
    Ok(Json(json!({ list_key(K): items, "next_page_token": next })))
}

pub async fn get<const K: u8>(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Res<Value> {
    let o = s.services.objects.get_browsed(&p, kind(K), &name).await?;
    if K == CONNECTION {
        let mut v = with_secret_options(&s, &p, std::slice::from_ref(&o)).await?;
        return Ok(Json(v.pop().unwrap_or_default()));
    }
    Ok(Json(browsed_json(&o.item, o.browse_only)))
}

/// The connections as openapi Connection, with secret_options: names per
/// data plane, as putConnectionSecrets recorded them.
async fn with_secret_options(
    s: &AppState,
    p: &Principal,
    connections: &[Browsed<UcObject>],
) -> Result<Vec<Value>, UcError> {
    let ids: Vec<Uuid> = connections.iter().map(|c| c.item.id).collect();
    let svc = &s.services.workspace_objects;
    let options = svc.connection_secret_options(p, &ids).await?;
    let mut out = Vec::with_capacity(connections.len());
    for b in connections {
        let c = &b.item;
        let mine: Vec<Value> = (options.iter())
            .filter(|o| o.connection_id == c.id)
            .map(|o| {
                json!({
                    "data_plane_id": o.data_plane_id,
                    "names": o.names,
                    "updated_at": o.updated_at,
                })
            })
            .collect();
        let mut item = browsed_json(c, b.browse_only);
        item["secret_options"] = json!(mine);
        out.push(item);
    }
    Ok(out)
}

/// Every create body: the union of the openapi Create* schemas.
#[derive(Deserialize, Default)]
pub struct CreateBody {
    #[serde(default)]
    catalog_name: Option<String>,
    #[serde(default)]
    schema_name: Option<String>,
    name: String,
    #[serde(default)]
    comment: Option<String>,
    #[serde(default)]
    volume_type: Option<String>,
    #[serde(default)]
    storage_location: Option<String>,
    #[serde(default)]
    input_params: Vec<FunctionParam>,
    #[serde(default)]
    data_type: Option<String>,
    #[serde(default)]
    routine_body: Option<String>,
    #[serde(default)]
    routine_definition: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    role_arn: Option<String>,
    #[serde(default)]
    access_key_id: Option<String>,
    #[serde(default)]
    secret_access_key: Option<String>,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    credential_name: Option<String>,
    #[serde(default)]
    connection_type: Option<String>,
    #[serde(default)]
    options: BTreeMap<String, String>,
}

fn need(v: Option<String>, name: &str) -> Result<String, UcError> {
    v.filter(|s| !s.is_empty()).ok_or_else(|| {
        UcError(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {name} is required"
        )))
    })
}

fn spec_request(code: u8, b: &mut CreateBody) -> Result<SpecRequest, UcError> {
    Ok(match code {
        VOLUME => SpecRequest::Volume {
            volume_type: need(b.volume_type.take(), "volume_type")?,
            storage_location: b.storage_location.take(),
        },
        FUNCTION => SpecRequest::Function {
            input_params: std::mem::take(&mut b.input_params),
            data_type: need(b.data_type.take(), "data_type")?,
            routine_body: b.routine_body.take(),
            routine_definition: need(b.routine_definition.take(), "routine_definition")?,
        },
        MODEL => SpecRequest::RegisteredModel,
        STORAGE_CREDENTIAL => SpecRequest::StorageCredential {
            kind: need(b.kind.take(), "kind")?,
            role_arn: b.role_arn.take(),
            access_key_id: b.access_key_id.take(),
            secret_access_key: b.secret_access_key.take(),
            read_only: b.read_only,
        },
        EXTERNAL_LOCATION => SpecRequest::ExternalLocation {
            url: need(b.url.take(), "url")?,
            credential_name: need(b.credential_name.take(), "credential_name")?,
            read_only: b.read_only,
        },
        CONNECTION => SpecRequest::Connection {
            connection_type: need(b.connection_type.take(), "connection_type")?,
            options: std::mem::take(&mut b.options),
        },
        _ => SpecRequest::ServiceCredential {
            role_arn: need(b.role_arn.take(), "role_arn")?,
        },
    })
}

pub async fn create<const K: u8>(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(mut b): Json<CreateBody>,
) -> Res<Value> {
    let spec = spec_request(K, &mut b)?;
    let req = NewObject {
        catalog_name: b.catalog_name,
        schema_name: b.schema_name,
        name: b.name,
        comment: b.comment,
        spec,
    };
    let o = s.services.objects.create(&p, req).await?;
    Ok(Json(object_json(&o)))
}

/// Every update body (openapi Update* schemas).
#[derive(Deserialize, Default)]
pub struct UpdateBody {
    new_name: Option<String>,
    owner: Option<String>,
    comment: Option<String>,
    read_only: Option<bool>,
    url: Option<String>,
    options: Option<BTreeMap<String, String>>,
}

pub async fn update<const K: u8>(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Json(b): Json<UpdateBody>,
) -> Res<Value> {
    let req = ObjectUpdate {
        new_name: b.new_name,
        owner: b.owner,
        comment: b.comment,
        read_only: b.read_only,
        url: b.url,
        options: b.options,
    };
    let o = s.services.objects.update(&p, kind(K), &name, req).await?;
    Ok(Json(object_json(&o)))
}

#[derive(Deserialize, Default)]
pub struct DeleteQuery {
    #[serde(default)]
    pub(super) force: bool,
}

pub async fn delete<const K: u8>(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Query(q): Query<DeleteQuery>,
) -> Res<Value> {
    s.services
        .objects
        .delete(&p, kind(K), &name, q.force)
        .await?;
    Ok(Json(json!({})))
}

pub async fn list_versions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(model): Path<String>,
) -> Res<Value> {
    let versions = s.services.objects.versions(&p, &model).await?;
    let items: Vec<Value> = versions.iter().map(|v| version_json(&model, v)).collect();
    Ok(Json(json!({ "model_versions": items })))
}

#[derive(Deserialize)]
pub struct VersionBody {
    source: String,
    comment: Option<String>,
    run_id: Option<String>,
}

pub async fn create_version(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(model): Path<String>,
    Json(b): Json<VersionBody>,
) -> Res<Value> {
    let req = NewVersion {
        source: b.source,
        comment: b.comment,
        run_id: b.run_id,
    };
    let v = s.services.objects.create_version(&p, &model, req).await?;
    Ok(Json(version_json(&model, &v)))
}

/// createAgentVersion's body (phase 17).
#[derive(Deserialize)]
pub struct AgentVersionBody {
    agent: Value,
    comment: Option<String>,
}

pub async fn create_agent_version(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(model): Path<String>,
    Json(b): Json<AgentVersionBody>,
) -> Res<Value> {
    let agent = AgentConfig::parse(b.agent).map_err(AppError::from)?;
    let svc = &s.services.objects;
    let v = svc
        .create_agent_version(&p, &model, agent, b.comment)
        .await?;
    Ok(Json(version_json(&model, &v)))
}

#[derive(Deserialize)]
pub struct AliasBody {
    version_num: i64,
}

pub async fn set_alias(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((model, alias)): Path<(String, String)>,
    Json(b): Json<AliasBody>,
) -> Res<Value> {
    let svc = &s.services.objects;
    let (alias, version) = svc.set_alias(&p, &model, &alias, b.version_num).await?;
    Ok(Json(json!({ "alias_name": alias, "version_num": version })))
}

pub async fn delete_alias(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((model, alias)): Path<(String, String)>,
) -> Res<Value> {
    s.services.objects.delete_alias(&p, &model, &alias).await?;
    Ok(Json(json!({})))
}
