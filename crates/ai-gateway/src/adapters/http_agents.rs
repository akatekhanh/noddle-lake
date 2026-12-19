//! HTTP of phase 17 (P17a): scoreEvaluationExample, appendEvaluationRows,
//! createTraceAssessment and listTraceAssessments. Agent runs themselves
//! are served by the chat and invocations routes (http.rs) - the invoke
//! service hands an agent entity to the agent service.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::http::{JsonBody, bearer, error, object};
use crate::application::eval::{EvalService, ScoreRequest, result_json};
use crate::application::review::ReviewService;
use crate::domain::AiError;
use crate::domain::eval::{Example, Scorer};
use crate::domain::review::AssessmentRequest;
use lake_query_gateway::adapters::cors::{self, CorsPolicy};

pub const SCORE: &str = "/api/1.0/ai/evaluations/score";
pub const DATASET_ROWS: &str = "/api/1.0/ai/evaluation-datasets/{table}/rows";
pub const ASSESSMENTS: &str = "/api/1.0/ai/serving-endpoints/{name}/assessments";

/// The phase 17 services.
#[derive(Clone)]
pub struct AgentRoutes {
    pub eval: Arc<EvalService>,
    pub review: Arc<ReviewService>,
}

/// The routes behind the gateway's CORS allowlist.
pub fn agents_router(services: AgentRoutes, cors: Arc<CorsPolicy>) -> Router {
    Router::new()
        .route(SCORE, post(score))
        .route(DATASET_ROWS, post(append_rows))
        .route(ASSESSMENTS, post(assess).get(list_assessments))
        .with_state(services)
        .layer(axum::middleware::from_fn_with_state(cors, cors::apply))
}

fn field<T: serde::de::DeserializeOwned>(body: &Value, key: &str) -> Result<T, AiError> {
    serde_json::from_value(body.get(key).cloned().unwrap_or(Value::Null))
        .map_err(|e| AiError::Invalid(format!("INVALID_PARAMETER_VALUE: {key}: {e}")))
}

async fn score(State(s): State<AgentRoutes>, headers: HeaderMap, body: JsonBody) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let body = object(body)?;
        let req = ScoreRequest {
            token,
            candidate_endpoint: field(&body, "candidate_endpoint")?,
            judge_endpoint: field(&body, "judge_endpoint")?,
            scorers: field::<Vec<Scorer>>(&body, "scorers")?,
            example: field::<Example>(&body, "example")?,
        };
        s.eval.score(req).await
    };
    match run.await {
        Ok(r) => Json(result_json(&r)).into_response(),
        Err(e) => error(e),
    }
}

async fn append_rows(
    State(s): State<AgentRoutes>,
    Path(table): Path<String>,
    headers: HeaderMap,
    body: JsonBody,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let rows: Vec<Example> = field(&object(body)?, "rows")?;
        s.review.append(&token, &table, rows).await
    };
    match run.await {
        Ok(n) => (StatusCode::ACCEPTED, Json(json!({ "queued": n }))).into_response(),
        Err(e) => error(e),
    }
}

async fn assess(
    State(s): State<AgentRoutes>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: JsonBody,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let req: AssessmentRequest = serde_json::from_value(object(body)?)
            .map_err(|e| AiError::Invalid(format!("INVALID_PARAMETER_VALUE: {e}")))?;
        s.review.assess(&token, &name, req).await
    };
    match run.await {
        Ok(a) => (
            StatusCode::ACCEPTED,
            Json(json!({ "assessment_id": a.assessment_id, "appended_to": a.appended_to })),
        )
            .into_response(),
        Err(e) => error(e),
    }
}

/// listTraceAssessments query parameters.
#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    pub trace_id: Option<String>,
    pub max_results: Option<u32>,
}

async fn list_assessments(
    State(s): State<AgentRoutes>,
    Path(name): Path<String>,
    headers: HeaderMap,
    params: Result<Query<ListParams>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let Ok(Query(p)) = params else {
            return Err(AiError::Invalid(
                "INVALID_PARAMETER_VALUE: max_results is an integer".into(),
            ));
        };
        s.review
            .list(&token, &name, p.trace_id.as_deref(), p.max_results)
            .await
    };
    match run.await {
        Ok(a) => Json(json!({ "assessments": a })).into_response(),
        Err(e) => error(e),
    }
}
