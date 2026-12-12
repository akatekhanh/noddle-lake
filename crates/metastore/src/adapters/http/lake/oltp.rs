//! /api/1.0/lake operational Postgres: database instances, synced tables and
//! change feeds (business-spec oltp). No Postgres secret appears here.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::super::uc::dto::{PermissionsList, UpdatePermissions};
use crate::application::oltp::{CreateChangeFeed, CreateInstance, CreateSyncedTable};
use crate::domain::{ChangeFeed, DatabaseInstance, SyncedTable};
use lake_kernel::application::PageRequest;

#[derive(Deserialize)]
pub struct CreateInstanceRequest {
    pub name: String,
}

#[derive(Deserialize)]
pub struct CreateSyncedTableRequest {
    pub database_instance: String,
    pub source_table: String,
    pub target_table: String,
    pub mode: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateChangeFeedRequest {
    pub database_instance: String,
    pub source_table: String,
    pub target_table: String,
}

#[derive(Deserialize)]
pub struct PageQuery {
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

/// List synced tables or change feeds of one instance.
#[derive(Deserialize)]
pub struct InstancePageQuery {
    pub database_instance: String,
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

#[derive(Serialize)]
pub struct InstanceDto {
    pub id: String,
    pub name: String,
    pub workspace_id: String,
    pub owner: String,
    pub state: &'static str,
    pub database: String,
    pub last_job_id: String,
    pub created_at: i64,
    pub capacity: String,
    pub backup_retention_days: i32,
}

impl From<DatabaseInstance> for InstanceDto {
    fn from(i: DatabaseInstance) -> Self {
        InstanceDto {
            database: i.database(),
            id: i.id.to_string(),
            name: i.name,
            workspace_id: i.workspace_id.to_string(),
            owner: i.owner,
            state: i.state.as_str(),
            last_job_id: i.last_job_id.to_string(),
            created_at: i.created_at.timestamp_millis(),
            capacity: i.capacity,
            backup_retention_days: i.backup_retention_days,
        }
    }
}

#[derive(Serialize)]
pub struct SyncedTableDto {
    pub id: String,
    pub instance_id: String,
    pub source_table: String,
    pub source_table_id: String,
    pub target_table: String,
    pub mode: &'static str,
    pub snapshot_id: i64,
    pub synced_snapshot_id: Option<i64>,
    pub last_job_id: String,
    pub created_by: String,
    pub created_at: i64,
    pub synced_at: Option<i64>,
}

impl From<SyncedTable> for SyncedTableDto {
    fn from(t: SyncedTable) -> Self {
        SyncedTableDto {
            id: t.id.to_string(),
            instance_id: t.instance_id.to_string(),
            source_table: t.source_table,
            source_table_id: t.source_table_id.to_string(),
            target_table: t.target_table,
            mode: t.mode.as_str(),
            snapshot_id: t.snapshot_id,
            synced_snapshot_id: t.synced_snapshot_id,
            last_job_id: t.last_job_id.to_string(),
            created_by: t.created_by,
            created_at: t.created_at.timestamp_millis(),
            synced_at: t.synced_at.map(|t| t.timestamp_millis()),
        }
    }
}

#[derive(Serialize)]
pub struct ChangeFeedDto {
    pub id: String,
    pub instance_id: String,
    pub source_table: String,
    pub target_table: String,
    pub target_table_id: String,
    pub slot_name: String,
    pub applied_lsn: Option<String>,
    pub last_job_id: String,
    pub created_by: String,
    pub created_at: i64,
}

impl From<ChangeFeed> for ChangeFeedDto {
    fn from(f: ChangeFeed) -> Self {
        ChangeFeedDto {
            slot_name: f.slot_name(),
            id: f.id.to_string(),
            instance_id: f.instance_id.to_string(),
            source_table: f.source_table,
            target_table: f.target_table,
            target_table_id: f.target_table_id.to_string(),
            applied_lsn: f.applied_lsn,
            last_job_id: f.last_job_id.to_string(),
            created_by: f.created_by,
            created_at: f.created_at.timestamp_millis(),
        }
    }
}

fn page<T: Serialize>(key: &str, items: Vec<T>, next: Option<String>) -> Json<Value> {
    let mut body = json!({ key: items });
    if let Some(token) = next {
        body["next_page_token"] = json!(token);
    }
    Json(body)
}

type Accepted<T> = Result<(StatusCode, Json<T>), UcError>;

pub async fn list_instances(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Result<Json<Value>, UcError> {
    let req = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (items, next) = s.services.oltp.list_instances(&p, req).await?;
    let dtos: Vec<InstanceDto> = items.into_iter().map(Into::into).collect();
    Ok(page("database_instances", dtos, next))
}

/// 202: recorded; its database is created by an oltp_provision job.
pub async fn create_instance(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateInstanceRequest>,
) -> Accepted<InstanceDto> {
    let req = CreateInstance { name: b.name };
    let i = s.services.oltp.create_instance(&p, req).await?;
    Ok((StatusCode::ACCEPTED, Json(i.into())))
}

pub async fn get_instance(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<InstanceDto>, UcError> {
    Ok(Json(s.services.oltp.get_instance(&p, &name).await?.into()))
}

pub async fn delete_instance(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<Value>, UcError> {
    s.services.oltp.delete_instance(&p, &name).await?;
    Ok(Json(json!({})))
}

pub async fn get_instance_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<PermissionsList>, UcError> {
    let acl = s.services.oltp.get_permissions(&p, &name).await?;
    Ok(Json(acl.into()))
}

/// Body: `{"changes": [{"principal", "add": [levels], "remove": [levels]}]}`.
pub async fn update_instance_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Json(b): Json<UpdatePermissions>,
) -> Result<Json<PermissionsList>, UcError> {
    let acl = s
        .services
        .oltp
        .update_permissions(&p, &name, b.into_changes())
        .await?;
    Ok(Json(acl.into()))
}

/// 200 once the record is gone; the drop of the Postgres object runs as
/// `cleanup_job_id` (see application::oltp).
fn cleanup(job: uuid::Uuid) -> Json<Value> {
    Json(json!({ "cleanup_job_id": job.to_string() }))
}

pub async fn list_synced(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<InstancePageQuery>,
) -> Result<Json<Value>, UcError> {
    let req = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (items, next) = s
        .services
        .oltp
        .list_synced(&p, &q.database_instance, req)
        .await?;
    let dtos: Vec<SyncedTableDto> = items.into_iter().map(Into::into).collect();
    Ok(page("synced_tables", dtos, next))
}

/// 202: recorded; the first copy is queued (P-PLANE-01).
pub async fn create_synced(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateSyncedTableRequest>,
) -> Accepted<SyncedTableDto> {
    let req = CreateSyncedTable {
        instance: b.database_instance,
        source_table: b.source_table,
        target_table: b.target_table,
        mode: b.mode,
    };
    let t = s.services.oltp.create_synced(&p, req).await?;
    Ok((StatusCode::ACCEPTED, Json(t.into())))
}

pub async fn get_synced(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<SyncedTableDto>, UcError> {
    Ok(Json(s.services.oltp.get_synced(&p, &id).await?.into()))
}

pub async fn delete_synced(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, UcError> {
    Ok(cleanup(s.services.oltp.delete_synced(&p, &id).await?))
}

pub async fn refresh_synced(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Accepted<SyncedTableDto> {
    let t = s.services.oltp.refresh_synced(&p, &id).await?;
    Ok((StatusCode::ACCEPTED, Json(t.into())))
}

pub async fn list_feeds(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<InstancePageQuery>,
) -> Result<Json<Value>, UcError> {
    let req = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (items, next) = s
        .services
        .oltp
        .list_feeds(&p, &q.database_instance, req)
        .await?;
    let dtos: Vec<ChangeFeedDto> = items.into_iter().map(Into::into).collect();
    Ok(page("change_feeds", dtos, next))
}

/// 202: recorded; the first run is queued.
pub async fn create_feed(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateChangeFeedRequest>,
) -> Accepted<ChangeFeedDto> {
    let req = CreateChangeFeed {
        instance: b.database_instance,
        source_table: b.source_table,
        target_table: b.target_table,
    };
    let f = s.services.oltp.create_feed(&p, req).await?;
    Ok((StatusCode::ACCEPTED, Json(f.into())))
}

pub async fn get_feed(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<ChangeFeedDto>, UcError> {
    Ok(Json(s.services.oltp.get_feed(&p, &id).await?.into()))
}

pub async fn delete_feed(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, UcError> {
    Ok(cleanup(s.services.oltp.delete_feed(&p, &id).await?))
}

pub async fn refresh_feed(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Accepted<ChangeFeedDto> {
    let f = s.services.oltp.refresh_feed(&p, &id).await?;
    Ok((StatusCode::ACCEPTED, Json(f.into())))
}
