//! /api/1.0/lake compute: engines, computes, their ACLs, start and stop,
//! attached-engine connection settings and secrets, and health
//! (business-spec compute, ADR-027).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::super::uc::dto::{PermissionsList, UpdatePermissions};
use crate::application::compute::{
    ComputeHealth, Connection, CreateCompute, IssuedSecret, UpdateCompute,
};
use crate::domain::compute::values::{enforces_policies, kinds, run_modes, tier};
use crate::domain::compute::{ComputeView, Engine, HealthSample, StateEvent};

#[derive(Deserialize)]
pub struct CreateComputeRequest {
    pub name: String,
    pub engine: String,
    pub kind: String,
    pub run_mode: Option<String>,
    pub placement: Option<String>,
    pub size: Option<String>,
    pub max_workers: Option<i32>,
    pub auto_stop_minutes: Option<i32>,
}

#[derive(Deserialize)]
pub struct UpdateComputeRequest {
    pub name: Option<String>,
    pub size: Option<String>,
    pub max_workers: Option<i32>,
    pub auto_stop_minutes: Option<i32>,
}

#[derive(Deserialize)]
pub struct ListComputesQuery {
    pub engine: Option<String>,
    pub kind: Option<String>,
}

#[derive(Deserialize)]
pub struct HealthQuery {
    pub window_minutes: Option<i64>,
}

#[derive(Serialize)]
pub struct EngineDto {
    pub name: &'static str,
    pub tier: &'static str,
    pub kinds: Vec<&'static str>,
    pub run_modes: Vec<&'static str>,
    pub enforces_policies: bool,
    pub version: Option<String>,
}

impl From<Engine> for EngineDto {
    fn from(e: Engine) -> Self {
        EngineDto {
            name: e.as_str(),
            tier: tier(e),
            kinds: kinds(e).iter().map(|k| k.as_str()).collect(),
            run_modes: run_modes(e).iter().map(|m| m.as_str()).collect(),
            enforces_policies: enforces_policies(e),
            version: None,
        }
    }
}

#[derive(Serialize)]
pub struct EnginesDto {
    pub engines: Vec<EngineDto>,
}

#[derive(Serialize)]
pub struct ComputeDto {
    pub id: String,
    pub name: String,
    pub engine: &'static str,
    pub kind: &'static str,
    pub run_mode: &'static str,
    pub placement: &'static str,
    pub size: Option<&'static str>,
    pub max_workers: i32,
    pub auto_stop_minutes: i32,
    pub state: &'static str,
    pub state_message: Option<String>,
    pub running_jobs: i64,
    pub queued_jobs: i64,
    pub principal: Option<String>,
    pub owner: String,
    pub created_at: i64,
    pub created_by: String,
    pub last_heartbeat_at: Option<i64>,
    pub caller_level: Option<&'static str>,
}

impl From<ComputeView> for ComputeDto {
    fn from(v: ComputeView) -> Self {
        let c = v.compute;
        ComputeDto {
            id: c.id.to_string(),
            name: c.name,
            engine: c.engine.as_str(),
            kind: c.kind.as_str(),
            run_mode: c.run_mode.as_str(),
            placement: c.placement.as_str(),
            size: c.size.map(|s| s.as_str()),
            max_workers: c.max_workers,
            auto_stop_minutes: c.auto_stop_minutes,
            state: c.state.as_str(),
            state_message: c.state_message,
            running_jobs: v.running_jobs,
            queued_jobs: v.queued_jobs,
            principal: c.principal,
            owner: c.owner,
            created_at: c.created_at.timestamp_millis(),
            created_by: c.created_by,
            last_heartbeat_at: c.last_heartbeat_at.map(|t| t.timestamp_millis()),
            caller_level: v.caller_level.map(|l| l.name()),
        }
    }
}

#[derive(Serialize)]
pub struct ComputesDto {
    pub computes: Vec<ComputeDto>,
}

#[derive(Serialize)]
pub struct ConnectionDto {
    pub engine: &'static str,
    pub principal: String,
    pub client_id: String,
    pub uc_url: String,
    pub iceberg_rest_url: String,
    pub catalogs: Vec<String>,
    pub properties: BTreeMap<String, String>,
}

impl From<Connection> for ConnectionDto {
    fn from(c: Connection) -> Self {
        ConnectionDto {
            engine: c.engine.as_str(),
            principal: c.principal,
            client_id: c.client_id.to_string(),
            uc_url: c.uc_url,
            iceberg_rest_url: c.iceberg_rest_url,
            catalogs: c.catalogs,
            properties: c.properties,
        }
    }
}

#[derive(Serialize)]
pub struct SecretDto {
    pub client_id: String,
    pub client_secret: String,
}

impl From<IssuedSecret> for SecretDto {
    fn from(s: IssuedSecret) -> Self {
        SecretDto {
            client_id: s.client_id.to_string(),
            client_secret: s.client_secret,
        }
    }
}

#[derive(Serialize)]
pub struct EventDto {
    pub at: i64,
    pub state: &'static str,
    pub message: Option<String>,
}

#[derive(Serialize)]
pub struct SampleDto {
    pub at: i64,
    pub running: i64,
    pub queued: i64,
}

#[derive(Serialize)]
pub struct AgentDto {
    pub id: String,
    pub last_heartbeat_at: Option<i64>,
    pub connected: bool,
}

#[derive(Serialize)]
pub struct HealthDto {
    pub compute_id: String,
    pub state: &'static str,
    pub timeline: Vec<EventDto>,
    pub running_jobs: i64,
    pub queued_jobs: i64,
    pub failures: i64,
    pub restarts: i64,
    pub samples: Vec<SampleDto>,
    pub agents: Vec<AgentDto>,
}

fn event(e: StateEvent) -> EventDto {
    EventDto {
        at: e.at.timestamp_millis(),
        state: e.state.as_str(),
        message: e.message,
    }
}

fn sample(s: HealthSample) -> SampleDto {
    SampleDto {
        at: s.at.timestamp_millis(),
        running: s.running,
        queued: s.queued,
    }
}

impl From<ComputeHealth> for HealthDto {
    fn from(h: ComputeHealth) -> Self {
        HealthDto {
            compute_id: h.compute_id.to_string(),
            state: h.state.as_str(),
            timeline: h.timeline.into_iter().map(event).collect(),
            running_jobs: h.running_jobs,
            queued_jobs: h.queued_jobs,
            failures: h.failures,
            restarts: h.restarts,
            samples: h.samples.into_iter().map(sample).collect(),
            agents: h
                .agents
                .into_iter()
                .map(|(id, at, connected)| AgentDto {
                    id,
                    last_heartbeat_at: at.map(|t| t.timestamp_millis()),
                    connected,
                })
                .collect(),
        }
    }
}

pub async fn list_engines(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Result<Json<EnginesDto>, UcError> {
    let engines = s.services.compute.engines(&p).await?;
    Ok(Json(EnginesDto {
        engines: engines.into_iter().map(Into::into).collect(),
    }))
}

pub async fn list_computes(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<ListComputesQuery>,
) -> Result<Json<ComputesDto>, UcError> {
    let views = s
        .services
        .compute
        .list(&p, q.engine.as_deref(), q.kind.as_deref())
        .await?;
    Ok(Json(ComputesDto {
        computes: views.into_iter().map(Into::into).collect(),
    }))
}

pub async fn create_compute(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateComputeRequest>,
) -> Result<(StatusCode, Json<ComputeDto>), UcError> {
    let req = CreateCompute {
        name: b.name,
        engine: b.engine,
        kind: b.kind,
        run_mode: b.run_mode,
        placement: b.placement,
        size: b.size,
        max_workers: b.max_workers,
        auto_stop_minutes: b.auto_stop_minutes,
    };
    let view = s.services.compute.create(&p, req).await?;
    Ok((StatusCode::CREATED, Json(view.into())))
}

pub async fn get_compute(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<ComputeDto>, UcError> {
    Ok(Json(s.services.compute.get(&p, &id).await?.into()))
}

pub async fn update_compute(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdateComputeRequest>,
) -> Result<Json<ComputeDto>, UcError> {
    let req = UpdateCompute {
        name: b.name,
        size: b.size,
        max_workers: b.max_workers,
        auto_stop_minutes: b.auto_stop_minutes,
    };
    Ok(Json(s.services.compute.update(&p, &id, req).await?.into()))
}

pub async fn delete_compute(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.compute.delete(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_compute_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<PermissionsList>, UcError> {
    let acl = s.services.compute.get_permissions(&p, &id).await?;
    Ok(Json(acl.into()))
}

/// Body: `{"changes": [{"principal", "add": [levels], "remove": [levels]}]}`.
pub async fn update_compute_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdatePermissions>,
) -> Result<Json<PermissionsList>, UcError> {
    let acl = s
        .services
        .compute
        .update_permissions(&p, &id, b.into_changes())
        .await?;
    Ok(Json(acl.into()))
}

pub async fn start_compute(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<ComputeDto>, UcError> {
    Ok(Json(s.services.compute.start(&p, &id).await?.into()))
}

pub async fn stop_compute(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<ComputeDto>, UcError> {
    Ok(Json(s.services.compute.stop(&p, &id).await?.into()))
}

pub async fn get_compute_connection(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<ConnectionDto>, UcError> {
    Ok(Json(s.services.compute.connection(&p, &id).await?.into()))
}

pub async fn rotate_compute_secret(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<SecretDto>, UcError> {
    Ok(Json(
        s.services.compute.rotate_secret(&p, &id).await?.into(),
    ))
}

pub async fn get_compute_health(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Query(q): Query<HealthQuery>,
) -> Result<Json<HealthDto>, UcError> {
    let health = s.services.compute.health(&p, &id, q.window_minutes).await?;
    Ok(Json(health.into()))
}
