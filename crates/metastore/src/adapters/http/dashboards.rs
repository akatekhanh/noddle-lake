//! Dashboards (phase 15, P15c): /api/1.0/lake/dashboards. Thin: the body is
//! the DashboardDefinition document, parsed and checked by the domain; the
//! draft is shown only from CAN_RUN up. Times are epoch ms. No body here is
//! audited: definitions carry SQL (the ACL changes through the permissions
//! API, whose bodies are).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::on;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::auth::Caller;
use super::error::UcError;
use super::{AppState, Route, route};
use crate::application::dashboards::DashboardView;
use crate::domain::dashboards::Definition;
use lake_kernel::application::PageRequest;

const DASHBOARDS: &str = "/1.0/lake/dashboards";
const DASHBOARD: &str = "/1.0/lake/dashboards/{id}";
const PUBLISH: &str = "/1.0/lake/dashboards/{id}/publish";

pub const ROUTES_DASHBOARDS: &[Route] = &[
    route("listDashboards", "get", DASHBOARDS, |f| on(f, list)),
    route("createDashboard", "post", DASHBOARDS, |f| on(f, create)),
    route("getDashboard", "get", DASHBOARD, |f| on(f, get)),
    route("updateDashboard", "put", DASHBOARD, |f| on(f, update)),
    route("deleteDashboard", "delete", DASHBOARD, |f| on(f, delete)),
    route("publishDashboard", "post", PUBLISH, |f| on(f, publish)),
];

/// operationId -> first openapi tag.
pub const SERVICES_DASHBOARDS: &[(&str, &str)] = &[
    ("listDashboards", "dashboards"),
    ("createDashboard", "dashboards"),
    ("getDashboard", "dashboards"),
    ("updateDashboard", "dashboards"),
    ("deleteDashboard", "dashboards"),
    ("publishDashboard", "dashboards"),
];

#[derive(Deserialize)]
pub struct PageQuery {
    pub page_token: Option<String>,
    pub max_results: Option<i64>,
}

#[derive(Serialize)]
pub struct PublishedDto {
    definition: Definition,
    published_at: i64,
    published_by: String,
}

/// openapi Dashboard.
#[derive(Serialize)]
pub struct DashboardDto {
    id: String,
    title: String,
    owner: String,
    caller_level: Option<&'static str>,
    draft: Option<Definition>,
    published: Option<PublishedDto>,
    has_unpublished_changes: bool,
    next_refresh_at: Option<i64>,
    created_at: i64,
    created_by: String,
    updated_at: i64,
    updated_by: String,
}

/// openapi DashboardSummary.
#[derive(Serialize)]
pub struct SummaryDto {
    id: String,
    title: String,
    owner: String,
    caller_level: Option<&'static str>,
    warehouse_id: Option<String>,
    published_at: Option<i64>,
    has_unpublished_changes: bool,
    updated_at: i64,
}

#[derive(Serialize)]
pub struct DashboardPage {
    dashboards: Vec<SummaryDto>,
    next_page_token: Option<String>,
}

impl From<DashboardView> for DashboardDto {
    fn from(v: DashboardView) -> Self {
        let draft = v.visible_draft().cloned();
        let title = v.title().to_string();
        let d = v.dashboard;
        DashboardDto {
            id: d.id.to_string(),
            title,
            caller_level: v.caller_level.map(|l| l.name()),
            has_unpublished_changes: d.has_unpublished_changes(),
            next_refresh_at: v.next_refresh_at.map(|t| t.timestamp_millis()),
            draft,
            published: d.published.map(|p| PublishedDto {
                definition: p.definition,
                published_at: p.published_at.timestamp_millis(),
                published_by: p.published_by,
            }),
            owner: d.owner,
            created_at: d.created_at.timestamp_millis(),
            created_by: d.created_by,
            updated_at: d.updated_at.timestamp_millis(),
            updated_by: d.updated_by,
        }
    }
}

impl From<DashboardView> for SummaryDto {
    fn from(v: DashboardView) -> Self {
        let title = v.title().to_string();
        let shown = match (&v.dashboard.published, v.visible_draft()) {
            (_, Some(draft)) => Some(draft),
            (Some(p), None) => Some(&p.definition),
            (None, None) => None,
        };
        let warehouse_id = shown.and_then(|d| d.warehouse_id).map(|w| w.to_string());
        let d = &v.dashboard;
        SummaryDto {
            id: d.id.to_string(),
            title,
            owner: d.owner.clone(),
            caller_level: v.caller_level.map(|l| l.name()),
            warehouse_id,
            published_at: d
                .published
                .as_ref()
                .map(|p| p.published_at.timestamp_millis()),
            has_unpublished_changes: d.has_unpublished_changes(),
            updated_at: d.updated_at.timestamp_millis(),
        }
    }
}

pub async fn list(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Result<Json<DashboardPage>, UcError> {
    let page = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (views, next) = s.services.dashboards.list(&p, page).await?;
    Ok(Json(DashboardPage {
        dashboards: views.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn create(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<DashboardDto>), UcError> {
    let view = s.services.dashboards.create(&p, body).await?;
    Ok((StatusCode::CREATED, Json(view.into())))
}

pub async fn get(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<DashboardDto>, UcError> {
    Ok(Json(s.services.dashboards.get(&p, &id).await?.into()))
}

pub async fn update(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<DashboardDto>, UcError> {
    Ok(Json(
        s.services.dashboards.update(&p, &id, body).await?.into(),
    ))
}

pub async fn delete(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.dashboards.delete(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn publish(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<DashboardDto>, UcError> {
    Ok(Json(s.services.dashboards.publish(&p, &id).await?.into()))
}
