//! Quality monitors (phase 17, P17b):
//! /api/2.1/unity-catalog/tables/{full_name}/monitor[/refreshes]. Thin:
//! application::quality decides everything (business-spec
//! quality_monitors); times are epoch ms as in TableInfo.

use axum::Json;
use axum::extract::{Path, State};
use axum::routing::on;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};

use super::auth::Caller;
use super::error::UcError;
use super::{AppState, Route, route};
use crate::application::quality::MonitorView;
use crate::domain::quality::MonitorRefresh;
use lake_catalog::domain::monitor::{ColumnKind, MonitorDefinition};

type Res<T> = Result<Json<T>, UcError>;

const MONITOR: &str = "/2.1/unity-catalog/tables/{full_name}/monitor";
const REFRESHES: &str = "/2.1/unity-catalog/tables/{full_name}/monitor/refreshes";

pub const ROUTES_QUALITY: &[Route] = &[
    route("getQualityMonitor", "get", MONITOR, |f| on(f, get)),
    route("createQualityMonitor", "post", MONITOR, |f| on(f, create)),
    route("updateQualityMonitor", "put", MONITOR, |f| on(f, update)),
    route("deleteQualityMonitor", "delete", MONITOR, |f| on(f, delete)),
    route("listQualityMonitorRefreshes", "get", REFRESHES, |f| {
        on(f, list_refreshes)
    }),
    route("runQualityMonitorRefresh", "post", REFRESHES, |f| {
        on(f, run_refresh)
    }),
];

/// operationId -> first openapi tag.
pub const SERVICES_QUALITY: &[(&str, &str)] = &[
    ("getQualityMonitor", "catalog"),
    ("createQualityMonitor", "catalog"),
    ("updateQualityMonitor", "catalog"),
    ("deleteQualityMonitor", "catalog"),
    ("listQualityMonitorRefreshes", "catalog"),
    ("runQualityMonitorRefresh", "catalog"),
];

/// The operations whose request body the audit keeps (x-audit-request-body).
pub const AUDITED_BODIES_QUALITY: &[&str] = &["createQualityMonitor", "updateQualityMonitor"];

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

#[derive(Serialize)]
pub struct RefreshJobDto {
    job_id: String,
    part: &'static str,
}

/// openapi QualityMonitorRefresh.
#[derive(Serialize)]
pub struct RefreshDto {
    refresh_id: String,
    state: &'static str,
    trigger: &'static str,
    jobs: Vec<RefreshJobDto>,
    error: Option<String>,
    created_at: i64,
    created_by: String,
    finished_at: Option<i64>,
}

impl From<MonitorRefresh> for RefreshDto {
    fn from(r: MonitorRefresh) -> Self {
        let mut jobs = vec![RefreshJobDto {
            job_id: r.profile_job.to_string(),
            part: "profile",
        }];
        jobs.extend(r.drift_job.map(|id| RefreshJobDto {
            job_id: id.to_string(),
            part: "drift",
        }));
        RefreshDto {
            refresh_id: r.id.to_string(),
            state: r.state.as_str(),
            trigger: r.trigger.as_str(),
            jobs,
            error: r.error,
            created_at: ms(r.created_at),
            created_by: r.created_by,
            finished_at: r.finished_at.map(ms),
        }
    }
}

#[derive(Serialize)]
pub struct MonitoredColumnDto {
    name: String,
    kind: ColumnKind,
}

/// openapi QualityMonitor.
#[derive(Serialize)]
pub struct MonitorDto {
    table_name: String,
    table_id: String,
    owner: String,
    workspace_id: String,
    definition: MonitorDefinition,
    profile_metrics_table_name: String,
    drift_metrics_table_name: String,
    monitored_columns: Vec<MonitoredColumnDto>,
    next_refresh_at: Option<i64>,
    latest_refresh: Option<RefreshDto>,
    created_at: i64,
    created_by: String,
    updated_at: Option<i64>,
    updated_by: Option<String>,
}

impl From<MonitorView> for MonitorDto {
    fn from(v: MonitorView) -> Self {
        let m = v.monitor;
        MonitorDto {
            table_name: v.table_name,
            table_id: m.table_id.to_string(),
            owner: m.owner,
            workspace_id: m.workspace_id.to_string(),
            definition: m.definition,
            profile_metrics_table_name: v.profile_table_name,
            drift_metrics_table_name: v.drift_table_name,
            monitored_columns: v
                .monitored
                .into_iter()
                .map(|(name, kind)| MonitoredColumnDto { name, kind })
                .collect(),
            next_refresh_at: m.next_refresh_at.map(ms),
            latest_refresh: v.latest_refresh.map(Into::into),
            created_at: ms(m.created_at),
            created_by: m.created_by,
            updated_at: m.updated_at.map(ms),
            updated_by: m.updated_by,
        }
    }
}

#[derive(Serialize)]
pub struct RefreshesDto {
    refreshes: Vec<RefreshDto>,
}

async fn get(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<MonitorDto> {
    Ok(Json(s.services.quality.get(&p, &full_name).await?.into()))
}

async fn create(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
    Json(def): Json<MonitorDefinition>,
) -> Res<MonitorDto> {
    let v = s.services.quality.create(&p, &full_name, def).await?;
    Ok(Json(v.into()))
}

async fn update(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
    Json(def): Json<MonitorDefinition>,
) -> Res<MonitorDto> {
    let v = s.services.quality.update(&p, &full_name, def).await?;
    Ok(Json(v.into()))
}

async fn delete(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<Value> {
    s.services.quality.delete(&p, &full_name).await?;
    Ok(Json(json!({})))
}

async fn list_refreshes(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<RefreshesDto> {
    let refreshes = s.services.quality.list_refreshes(&p, &full_name).await?;
    Ok(Json(RefreshesDto {
        refreshes: refreshes.into_iter().map(Into::into).collect(),
    }))
}

async fn run_refresh(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<RefreshDto> {
    let r = s.services.quality.run_refresh(&p, &full_name).await?;
    Ok(Json(r.into()))
}
