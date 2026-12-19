//! Q&A spaces (phase 16, P16a): /api/1.0/lake/qa-spaces. Thin: the body is
//! the QaSpaceDefinition document, parsed and checked by the domain; the
//! curation material (instructions, trusted queries, benchmarks) is shown
//! only from CAN_EDIT up. Times are epoch ms. No body here is audited:
//! definitions carry SQL (the ACL changes through the permissions API,
//! whose bodies are).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::on;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::auth::Caller;
use super::error::UcError;
use super::{AppState, Route, route};
use crate::application::qa_spaces::QaSpaceView;
use crate::domain::qa_spaces::Definition;
use lake_kernel::application::PageRequest;

const SPACES: &str = "/1.0/lake/qa-spaces";
const SPACE: &str = "/1.0/lake/qa-spaces/{id}";

pub const ROUTES_QA_SPACES: &[Route] = &[
    route("listQaSpaces", "get", SPACES, |f| on(f, list)),
    route("createQaSpace", "post", SPACES, |f| on(f, create)),
    route("getQaSpace", "get", SPACE, |f| on(f, get)),
    route("updateQaSpace", "put", SPACE, |f| on(f, update)),
    route("deleteQaSpace", "delete", SPACE, |f| on(f, delete)),
];

/// operationId -> first openapi tag.
pub const SERVICES_QA_SPACES: &[(&str, &str)] = &[
    ("listQaSpaces", "qa_spaces"),
    ("createQaSpace", "qa_spaces"),
    ("getQaSpace", "qa_spaces"),
    ("updateQaSpace", "qa_spaces"),
    ("deleteQaSpace", "qa_spaces"),
];

#[derive(Deserialize)]
pub struct PageQuery {
    pub page_token: Option<String>,
    pub max_results: Option<i64>,
}

/// openapi QaSpace.
#[derive(Serialize)]
pub struct QaSpaceDto {
    id: String,
    owner: String,
    caller_level: Option<&'static str>,
    definition: Definition,
    curation_visible: bool,
    created_at: i64,
    created_by: String,
    updated_at: i64,
    updated_by: String,
}

/// openapi QaSpaceSummary.
#[derive(Serialize)]
pub struct SummaryDto {
    id: String,
    title: String,
    description: Option<String>,
    owner: String,
    caller_level: Option<&'static str>,
    warehouse_id: Option<String>,
    asset_count: usize,
    updated_at: i64,
}

#[derive(Serialize)]
pub struct SpacePage {
    spaces: Vec<SummaryDto>,
    next_page_token: Option<String>,
}

impl From<QaSpaceView> for QaSpaceDto {
    fn from(v: QaSpaceView) -> Self {
        let definition = v.definition();
        let curation_visible = v.curation_visible();
        let s = v.space;
        QaSpaceDto {
            id: s.id.to_string(),
            owner: s.owner,
            caller_level: v.caller_level.map(|l| l.name()),
            definition,
            curation_visible,
            created_at: s.created_at.timestamp_millis(),
            created_by: s.created_by,
            updated_at: s.updated_at.timestamp_millis(),
            updated_by: s.updated_by,
        }
    }
}

impl From<QaSpaceView> for SummaryDto {
    fn from(v: QaSpaceView) -> Self {
        let s = v.space;
        let d = s.definition;
        SummaryDto {
            id: s.id.to_string(),
            title: d.title,
            description: d.description,
            owner: s.owner,
            caller_level: v.caller_level.map(|l| l.name()),
            warehouse_id: d.warehouse_id.map(|w| w.to_string()),
            asset_count: d.assets.len(),
            updated_at: s.updated_at.timestamp_millis(),
        }
    }
}

pub async fn list(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Result<Json<SpacePage>, UcError> {
    let page = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (views, next) = s.services.qa_spaces.list(&p, page).await?;
    Ok(Json(SpacePage {
        spaces: views.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn create(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<QaSpaceDto>), UcError> {
    let view = s.services.qa_spaces.create(&p, body).await?;
    Ok((StatusCode::CREATED, Json(view.into())))
}

pub async fn get(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<QaSpaceDto>, UcError> {
    Ok(Json(s.services.qa_spaces.get(&p, &id).await?.into()))
}

pub async fn update(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<QaSpaceDto>, UcError> {
    Ok(Json(
        s.services.qa_spaces.update(&p, &id, body).await?.into(),
    ))
}

pub async fn delete(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.qa_spaces.delete(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
