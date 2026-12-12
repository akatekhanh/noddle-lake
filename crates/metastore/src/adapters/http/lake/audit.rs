//! /api/1.0/lake/audit-events, /api/1.0/lake/workspaces/{id}/audit-events
//! and /api/1.0/lake/system-tables (business-spec audit, system_catalog).

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use crate::application::audit::ListAuditEvents;
use crate::application::system::SystemTableView;
use crate::domain::AuditEvent;
use lake_catalog::domain::system::SYSTEM_CATALOG;
use lake_kernel::application::PageRequest;

type Res<T> = Result<Json<T>, UcError>;

#[derive(Deserialize)]
pub struct AuditEventsQuery {
    pub principal: Option<String>,
    pub action: Option<String>,
    pub outcome: Option<String>,
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub workspace_id: Option<String>,
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

impl AuditEventsQuery {
    fn into_request(self, workspace_filter: bool) -> ListAuditEvents {
        ListAuditEvents {
            principal: self.principal,
            action: self.action,
            outcome: self.outcome,
            start_time: self.start_time,
            end_time: self.end_time,
            workspace_id: self.workspace_id.filter(|_| workspace_filter),
            page: PageRequest {
                max_results: self.max_results,
                page_token: self.page_token,
            },
        }
    }
}

/// The AuditEvent schema.
#[derive(Serialize)]
pub struct AuditEventDto {
    pub event_id: String,
    pub event_time: i64,
    pub workspace_id: Option<String>,
    pub principal: Option<String>,
    pub internal: bool,
    pub job_id: Option<String>,
    pub source_address: Option<String>,
    pub user_agent: Option<String>,
    pub service: String,
    pub action: String,
    pub method: String,
    pub path: String,
    pub status_code: i32,
    pub error_code: Option<String>,
    pub request_params: Option<Value>,
}

impl From<AuditEvent> for AuditEventDto {
    fn from(e: AuditEvent) -> Self {
        AuditEventDto {
            event_id: e.event_id.to_string(),
            event_time: e.event_time.timestamp_millis(),
            workspace_id: e.workspace_id.map(|w| w.to_string()),
            principal: e.principal,
            internal: e.internal,
            job_id: e.job_id.map(|j| j.to_string()),
            source_address: e.source_address,
            user_agent: e.user_agent,
            service: e.service,
            action: e.action,
            method: e.method,
            path: e.path,
            status_code: e.status_code,
            error_code: e.error_code,
            request_params: e.request_params,
        }
    }
}

#[derive(Serialize)]
pub struct AuditEventList {
    pub events: Vec<AuditEventDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

fn list((events, next): (Vec<AuditEvent>, Option<String>)) -> AuditEventList {
    AuditEventList {
        events: events.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }
}

pub async fn list_audit_events(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<AuditEventsQuery>,
) -> Res<AuditEventList> {
    let page = s.services.audit.list(&p, q.into_request(true)).await?;
    Ok(Json(list(page)))
}

pub async fn list_workspace_audit_events(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Query(q): Query<AuditEventsQuery>,
) -> Res<AuditEventList> {
    let req = q.into_request(false);
    let page = s.services.audit.list_workspace(&p, &id, req).await?;
    Ok(Json(list(page)))
}

#[derive(Serialize)]
pub struct ColumnDto {
    pub name: &'static str,
    #[serde(rename = "type")]
    pub kind: &'static str,
}

#[derive(Serialize)]
pub struct LastJobDto {
    pub id: String,
    pub status: &'static str,
}

#[derive(Serialize)]
pub struct SystemTableDto {
    pub full_name: String,
    pub key_columns: Vec<&'static str>,
    pub columns: Vec<ColumnDto>,
    pub pending_rows: i64,
    pub last_exported_at: Option<i64>,
    pub last_job: Option<LastJobDto>,
}

impl From<SystemTableView> for SystemTableDto {
    fn from(v: SystemTableView) -> Self {
        SystemTableDto {
            full_name: v.table.full_name(),
            key_columns: v.table.key.to_vec(),
            columns: v
                .table
                .columns
                .iter()
                .map(|(name, t)| ColumnDto {
                    name,
                    kind: t.as_str(),
                })
                .collect(),
            pending_rows: v.pending_rows,
            last_exported_at: v.last_exported_at.map(|t| t.timestamp_millis()),
            last_job: v.last_job.map(|(id, status)| LastJobDto {
                id: id.to_string(),
                status: status.as_str(),
            }),
        }
    }
}

#[derive(Serialize)]
pub struct SystemTablesDto {
    pub catalog: &'static str,
    pub tables: Vec<SystemTableDto>,
}

pub async fn list_system_tables(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Res<SystemTablesDto> {
    let tables = s.services.system.list_tables(&p).await?;
    Ok(Json(SystemTablesDto {
        catalog: SYSTEM_CATALOG,
        tables: tables.into_iter().map(Into::into).collect(),
    }))
}
