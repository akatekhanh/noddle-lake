//! /api/1.0/lake phase-8 operations served by the control plane:
//! listQueryHistory (M1 only) and the daily use of database instances
//! (setDatabaseInstanceState, listDatabaseBackups, createDatabaseBackup).

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::oltp::InstanceDto;
use crate::application::oltp::SetInstanceState;
use crate::domain::insights::{HistoryFilter, QueryHistoryEntry};
use crate::domain::oltp_daily::DatabaseBackup;
use lake_kernel::application::AppError;

#[derive(Deserialize)]
pub struct HistoryQuery {
    pub compute_id: Option<String>,
    pub principal: Option<String>,
    pub status: Option<String>,
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub min_duration_ms: Option<i64>,
    pub page_token: Option<String>,
}

#[derive(Serialize)]
pub struct HistoryEntryDto {
    pub statement_id: Uuid,
    pub principal: String,
    pub compute_id: Uuid,
    pub compute_name: String,
    pub source: String,
    pub statement_kind: String,
    pub tables: Vec<String>,
    pub status: String,
    pub error_class: Option<String>,
    pub started_at: i64,
    pub duration_ms: Option<i64>,
    pub rows: Option<i64>,
    pub bytes_read: Option<i64>,
}

impl From<QueryHistoryEntry> for HistoryEntryDto {
    fn from(e: QueryHistoryEntry) -> Self {
        HistoryEntryDto {
            statement_id: e.statement_id,
            principal: e.principal,
            compute_id: e.compute_id,
            compute_name: e.compute_name,
            source: e.source,
            statement_kind: e.statement_kind,
            tables: e.tables,
            status: e.status,
            error_class: e.error_class,
            started_at: e.started_at,
            duration_ms: e.duration_ms,
            rows: e.rows,
            bytes_read: e.bytes_read,
        }
    }
}

#[derive(Serialize)]
pub struct HistoryPageDto {
    pub entries: Vec<HistoryEntryDto>,
    pub next_page_token: Option<String>,
}

pub async fn list_query_history(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<HistoryPageDto>, UcError> {
    let compute_id = match q.compute_id.filter(|c| !c.is_empty()) {
        Some(c) => Some(Uuid::parse_str(&c).map_err(|_| {
            AppError::invalid("INVALID_PARAMETER_VALUE: compute_id must be a UUID")
        })?),
        None => None,
    };
    let filter = HistoryFilter {
        compute_id,
        principal: q.principal.filter(|v| !v.is_empty()),
        status: q.status.filter(|v| !v.is_empty()),
        start_time: q.start_time,
        end_time: q.end_time,
        min_duration_ms: q.min_duration_ms,
    };
    let (entries, next) = s
        .services
        .insights
        .list_query_history(&p, filter, q.page_token.as_deref())
        .await?;
    Ok(Json(HistoryPageDto {
        entries: entries.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetStateRequest {
    pub state: String,
    pub capacity: Option<String>,
    pub backup_retention_days: Option<i32>,
}

pub async fn set_instance_state(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Json(b): Json<SetStateRequest>,
) -> Result<Json<InstanceDto>, UcError> {
    let req = SetInstanceState {
        state: b.state,
        capacity: b.capacity,
        backup_retention_days: b.backup_retention_days,
    };
    Ok(Json(
        s.services.oltp.set_state(&p, &name, req).await?.into(),
    ))
}

#[derive(Serialize)]
pub struct BackupDto {
    pub backup_id: Uuid,
    pub state: &'static str,
    pub kind: &'static str,
    pub size_bytes: Option<i64>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
}

impl From<DatabaseBackup> for BackupDto {
    fn from(b: DatabaseBackup) -> Self {
        BackupDto {
            backup_id: b.id,
            state: b.state(),
            kind: b.kind.as_str(),
            size_bytes: b.size_bytes,
            created_at: b.created_at.timestamp_millis(),
            expires_at: b.expires_at.map(|t| t.timestamp_millis()),
        }
    }
}

#[derive(Serialize)]
pub struct BackupsDto {
    pub backups: Vec<BackupDto>,
}

pub async fn list_backups(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<BackupsDto>, UcError> {
    let backups = s.services.oltp.list_backups(&p, &name).await?;
    Ok(Json(BackupsDto {
        backups: backups.into_iter().map(Into::into).collect(),
    }))
}

pub async fn create_backup(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<BackupDto>, UcError> {
    Ok(Json(s.services.oltp.create_backup(&p, &name).await?.into()))
}
