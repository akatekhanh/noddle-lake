//! Metric views (phase 15, P15a): /api/2.1/unity-catalog/metric-views.
//! Thin: lake-catalog's MetricViewService decides everything (business-spec
//! metric_views); times are epoch ms as in TableInfo.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::routing::on;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::auth::Caller;
use super::error::UcError;
use super::{AppState, Route, route};
use lake_catalog::application::browse::Browsed;
use lake_catalog::application::metric_views::{
    CreateMetricView, MetricView, UpdateMetricView, Validation,
};
use lake_catalog::domain::metric_view::{MetricViewSpec, Problem};
use lake_kernel::application::AppError;

type Res<T> = Result<Json<T>, UcError>;

const VIEWS: &str = "/2.1/unity-catalog/metric-views";
const VALIDATE: &str = "/2.1/unity-catalog/metric-views/validate";
const VIEW: &str = "/2.1/unity-catalog/metric-views/{full_name}";

pub const ROUTES_METRIC_VIEWS: &[Route] = &[
    route("listMetricViews", "get", VIEWS, |f| on(f, list)),
    route("createMetricView", "post", VIEWS, |f| on(f, create)),
    route("validateMetricView", "post", VALIDATE, |f| on(f, validate)),
    route("getMetricView", "get", VIEW, |f| on(f, get)),
    route("updateMetricView", "patch", VIEW, |f| on(f, update)),
    route("deleteMetricView", "delete", VIEW, |f| on(f, delete)),
];

/// operationId -> first openapi tag.
pub const SERVICES_METRIC_VIEWS: &[(&str, &str)] = &[
    ("listMetricViews", "catalog"),
    ("createMetricView", "catalog"),
    ("validateMetricView", "catalog"),
    ("getMetricView", "catalog"),
    ("updateMetricView", "catalog"),
    ("deleteMetricView", "catalog"),
];

/// The operations whose request body the audit keeps (x-audit-request-body).
pub const AUDITED_BODIES_METRIC_VIEWS: &[&str] = &["createMetricView", "updateMetricView"];

/// openapi MetricView.
#[derive(Serialize)]
pub struct MetricViewDto {
    table_id: String,
    name: String,
    catalog_name: String,
    schema_name: String,
    full_name: String,
    owner: String,
    comment: Option<String>,
    definition: String,
    spec: MetricViewSpec,
    sources: Vec<String>,
    browse_only: bool,
    created_at: i64,
    created_by: String,
    updated_at: Option<i64>,
    updated_by: Option<String>,
}

impl From<Browsed<MetricView>> for MetricViewDto {
    fn from(b: Browsed<MetricView>) -> Self {
        let MetricView {
            table: t,
            definition: d,
        } = b.item;
        MetricViewDto {
            table_id: t.id.to_string(),
            full_name: t.full_name(),
            name: t.name,
            catalog_name: t.catalog_name,
            schema_name: t.schema_name,
            owner: t.audit.owner,
            comment: t.comment,
            definition: d.yaml,
            spec: d.spec,
            sources: d.sources,
            browse_only: b.browse_only,
            created_at: t.audit.created_at.timestamp_millis(),
            created_by: t.audit.created_by,
            updated_at: t.audit.updated_at.map(|u| u.timestamp_millis()),
            updated_by: t.audit.updated_by,
        }
    }
}

/// Created or changed by its owner or a MANAGE holder: never browse-only.
fn managed(v: MetricView) -> MetricViewDto {
    Browsed {
        item: v,
        browse_only: false,
    }
    .into()
}

#[derive(Serialize)]
pub struct ListDto {
    metric_views: Vec<MetricViewDto>,
}

#[derive(Serialize)]
pub struct ValidationDto {
    valid: bool,
    errors: Vec<Problem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spec: Option<MetricViewSpec>,
    sources: Vec<String>,
}

impl From<Validation> for ValidationDto {
    fn from(v: Validation) -> Self {
        let (spec, sources) = match v.validated {
            Some(ok) => (Some(ok.spec), ok.sources),
            None => (None, vec![]),
        };
        ValidationDto {
            valid: v.problems.is_empty(),
            errors: v.problems,
            spec,
            sources,
        }
    }
}

#[derive(Deserialize)]
pub struct ListQuery {
    catalog_name: Option<String>,
    schema_name: Option<String>,
}

fn required<'a>(v: &'a Option<String>, name: &str) -> Result<&'a str, UcError> {
    v.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| {
        AppError::invalid(format!("INVALID_PARAMETER_VALUE: {name} is required")).into()
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateBody {
    catalog_name: String,
    schema_name: String,
    name: String,
    definition: String,
    comment: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateBody {
    definition: Option<String>,
    comment: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateBody {
    definition: String,
}

async fn list(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<ListQuery>,
) -> Res<ListDto> {
    let catalog = required(&q.catalog_name, "catalog_name")?;
    let schema = required(&q.schema_name, "schema_name")?;
    let views = s.services.metric_views.list(&p, catalog, schema).await?;
    Ok(Json(ListDto {
        metric_views: views.into_iter().map(Into::into).collect(),
    }))
}

async fn create(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateBody>,
) -> Res<MetricViewDto> {
    let req = CreateMetricView {
        catalog_name: b.catalog_name,
        schema_name: b.schema_name,
        name: b.name,
        definition: b.definition,
        comment: b.comment,
    };
    Ok(Json(managed(
        s.services.metric_views.create(&p, req).await?,
    )))
}

async fn validate(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<ValidateBody>,
) -> Res<ValidationDto> {
    let v = s.services.metric_views.validate(&p, &b.definition).await?;
    Ok(Json(v.into()))
}

async fn get(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<MetricViewDto> {
    Ok(Json(
        s.services.metric_views.get(&p, &full_name).await?.into(),
    ))
}

async fn update(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
    Json(b): Json<UpdateBody>,
) -> Res<MetricViewDto> {
    let req = UpdateMetricView {
        definition: b.definition,
        comment: b.comment,
    };
    let v = s.services.metric_views.update(&p, &full_name, req).await?;
    Ok(Json(managed(v)))
}

async fn delete(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<Value> {
    s.services.metric_views.delete(&p, &full_name).await?;
    Ok(Json(json!({})))
}
