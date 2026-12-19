//! Evaluation datasets and runs (phase 17, P17a):
//! /api/1.0/lake/ai/evaluation-datasets and /evaluation-runs. Thin: the
//! service checks and records definitions only; rows, answers and labels
//! never come here. Times are epoch ms.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::on;
use serde::Deserialize;
use serde_json::{Value, json};

use super::auth::Caller;
use super::error::UcError;
use super::{AppState, Route, route};
use crate::application::ai::evaluation::{NewRun, dataset_json, run_json};
use crate::domain::ai::evaluation::Scorer;

const DATASETS: &str = "/1.0/lake/ai/evaluation-datasets";
const DATASET: &str = "/1.0/lake/ai/evaluation-datasets/{id}";
const RUNS: &str = "/1.0/lake/ai/evaluation-runs";
const RUN: &str = "/1.0/lake/ai/evaluation-runs/{id}";

pub const ROUTES_EVALUATIONS: &[Route] = &[
    route("listEvaluationDatasets", "get", DATASETS, |f| {
        on(f, list_datasets)
    }),
    route("createEvaluationDataset", "post", DATASETS, |f| {
        on(f, create_dataset)
    }),
    route("deleteEvaluationDataset", "delete", DATASET, |f| {
        on(f, delete_dataset)
    }),
    route("listEvaluationRuns", "get", RUNS, |f| on(f, list_runs)),
    route("createEvaluationRun", "post", RUNS, |f| on(f, create_run)),
    route("getEvaluationRun", "get", RUN, |f| on(f, get_run)),
];

/// operationId -> first openapi tag.
pub const SERVICES_EVALUATIONS: &[(&str, &str)] = &[
    ("listEvaluationDatasets", "ai"),
    ("createEvaluationDataset", "ai"),
    ("deleteEvaluationDataset", "ai"),
    ("listEvaluationRuns", "ai"),
    ("createEvaluationRun", "ai"),
    ("getEvaluationRun", "ai"),
];

/// Bodies the audit keeps: names, endpoints and scorers (no rows).
pub const AUDITED_BODIES_EVALUATIONS: &[&str] = &["createEvaluationDataset", "createEvaluationRun"];

pub async fn list_datasets(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Result<Json<Value>, UcError> {
    let views = s.services.ai.list_datasets(&p).await?;
    let items: Vec<Value> = views.iter().map(dataset_json).collect();
    Ok(Json(json!({ "datasets": items })))
}

#[derive(Deserialize)]
pub struct DatasetBody {
    table: String,
    #[serde(default)]
    create: bool,
}

pub async fn create_dataset(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<DatasetBody>,
) -> Result<(StatusCode, Json<Value>), UcError> {
    let v = s.services.ai.create_dataset(&p, &b.table, b.create).await?;
    Ok((StatusCode::CREATED, Json(dataset_json(&v))))
}

pub async fn delete_dataset(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.ai.delete_dataset(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RunsQuery {
    dataset_id: Option<String>,
}

pub async fn list_runs(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<RunsQuery>,
) -> Result<Json<Value>, UcError> {
    let views = s.services.ai.list_runs(&p, q.dataset_id.as_deref()).await?;
    let items: Vec<Value> = views.iter().map(run_json).collect();
    Ok(Json(json!({ "runs": items })))
}

#[derive(Deserialize)]
pub struct RunBody {
    dataset_id: String,
    candidate_endpoint: String,
    judge_endpoint: Option<String>,
    scorers: Vec<Scorer>,
    label: Option<String>,
    max_rows: Option<i32>,
    compute_id: Option<String>,
}

pub async fn create_run(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<RunBody>,
) -> Result<(StatusCode, Json<Value>), UcError> {
    let req = NewRun {
        dataset_id: b.dataset_id,
        candidate_endpoint: b.candidate_endpoint,
        judge_endpoint: b.judge_endpoint,
        scorers: b.scorers,
        label: b.label,
        max_rows: b.max_rows,
        compute_id: b.compute_id,
    };
    let v = s.services.ai.create_run(&p, req).await?;
    Ok((StatusCode::CREATED, Json(run_json(&v))))
}

pub async fn get_run(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, UcError> {
    Ok(Json(run_json(&s.services.ai.get_run(&p, &id).await?)))
}
