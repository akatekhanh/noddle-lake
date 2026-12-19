//! HTTP surface (axum). `ROUTES` is what the router serves; a test compares
//! it with the openapi operations marked `x-served-by: ai_gateway`.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio_stream::wrappers::ReceiverStream;

use super::{http_agents, http_assistant, http_mcp, http_qa, http_traces};
use crate::application::assistant::AssistantService;
use crate::application::invoke::{CallMeta, InvokeRequest, InvokeService, Invoked, Route};
use crate::application::qa::QaService;
use crate::application::traces::TraceService;
use crate::application::vector::{VectorQuery, VectorService};
use crate::domain::AiError;
use lake_query_gateway::adapters::cors::{self, CorsPolicy};
use lake_query_gateway::application::query::UNAVAILABLE_MESSAGE;

const INVOCATIONS: &str = "/api/1.0/ai/serving-endpoints/{name}/invocations";
const CHAT: &str = "/api/1.0/ai/v1/chat/completions";
const EMBEDDINGS: &str = "/api/1.0/ai/v1/embeddings";
const INDEX_QUERY: &str = "/api/1.0/ai/vector-search/indexes/{name}/query";
const TRACES: &str = "/api/1.0/ai/serving-endpoints/{name}/traces";
const TRACE: &str = "/api/1.0/ai/serving-endpoints/{name}/traces/{trace_id}";
const ASSISTANT: &str = "/api/1.0/ai/assistant/chat";
const QA_CONVERSATIONS: &str = "/api/1.0/ai/qa-spaces/{space_id}/conversations";
const QA_CONVERSATION: &str = "/api/1.0/ai/qa-spaces/{space_id}/conversations/{conversation_id}";
const QA_MESSAGES: &str =
    "/api/1.0/ai/qa-spaces/{space_id}/conversations/{conversation_id}/messages";
const QA_RATE: &str = "/api/1.0/ai/qa-spaces/{space_id}/conversations/{conversation_id}/messages/{message_id}/feedback";
const QA_FEEDBACK: &str = "/api/1.0/ai/qa-spaces/{space_id}/feedback";
const QA_BENCHMARKS: &str = "/api/1.0/ai/qa-spaces/{space_id}/benchmarks/run";

/// (method, path) of every route, paths as served (openapi path under /api).
pub const ROUTES: &[(&str, &str)] = &[
    ("POST", INVOCATIONS),
    ("POST", CHAT),
    ("POST", EMBEDDINGS),
    ("POST", INDEX_QUERY),
    ("POST", TRACES),
    ("GET", TRACES),
    ("GET", TRACE),
    ("POST", ASSISTANT),
    ("POST", QA_CONVERSATIONS),
    ("GET", QA_CONVERSATIONS),
    ("GET", QA_CONVERSATION),
    ("POST", QA_MESSAGES),
    ("POST", QA_RATE),
    ("GET", QA_FEEDBACK),
    ("POST", QA_BENCHMARKS),
    // The managed MCP servers (phase 16; http_mcp::mcp_router).
    ("POST", http_mcp::MCP_FUNCTIONS),
    ("POST", http_mcp::MCP_VECTOR_SEARCH),
    ("POST", http_mcp::MCP_SQL),
    ("POST", http_mcp::MCP_QA_SPACE),
    // Phase 17: evaluation and the review app (http_agents::agents_router).
    ("POST", http_agents::SCORE),
    ("POST", http_agents::DATASET_ROWS),
    ("POST", http_agents::ASSESSMENTS),
    ("GET", http_agents::ASSESSMENTS),
];

/// Response headers of a served call (phase 13).
const SERVED_ENTITY: &str = "x-lake-served-entity";
const FALLBACK_FROM: &str = "x-lake-fallback-from";
const TRACE_ID: &str = "x-lake-trace-id";

/// Default num_results of queryVectorIndex.
const DEFAULT_RESULTS: u32 = 10;

/// Every use case the gateway serves.
#[derive(Clone)]
pub struct Services {
    pub invoke: Arc<InvokeService>,
    pub vector: Arc<VectorService>,
    pub traces: Arc<TraceService>,
    /// The SQL assistant (phase 15).
    pub assistant: Arc<AssistantService>,
    /// Q&A spaces (phase 16).
    pub qa: Arc<QaService>,
}

/// UC-style ErrorResponse.
#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub error_code: &'static str,
    pub message: String,
}

/// queryVectorIndex request body.
#[derive(Debug, Deserialize)]
pub struct QueryBody {
    pub query_text: Option<String>,
    pub query_vector: Option<Vec<f64>>,
    #[serde(default)]
    pub columns: Vec<String>,
    pub num_results: Option<u32>,
    pub filters: Option<Map<String, Value>>,
}

/// The gateway's routes behind the CORS allowlist (`cors::apply`).
pub fn router(services: Services, cors: Arc<CorsPolicy>) -> Router {
    Router::new()
        .route(INVOCATIONS, post(invocations))
        .route(CHAT, post(chat))
        .route(EMBEDDINGS, post(embeddings))
        .route(INDEX_QUERY, post(query_index))
        .route(TRACES, post(http_traces::export).get(http_traces::list))
        .route(TRACE, get(http_traces::trace))
        .route(ASSISTANT, post(http_assistant::ask))
        .route(
            QA_CONVERSATIONS,
            post(http_qa::create_conversation).get(http_qa::list_conversations),
        )
        .route(QA_CONVERSATION, get(http_qa::get_conversation))
        .route(QA_MESSAGES, post(http_qa::ask))
        .route(QA_RATE, post(http_qa::rate))
        .route(QA_FEEDBACK, get(http_qa::feedback))
        .route(QA_BENCHMARKS, post(http_qa::benchmarks))
        .with_state(services)
        .layer(axum::middleware::from_fn_with_state(cors, cors::apply))
        .layer(axum::middleware::from_fn(expose))
}

/// Lets an allowed browser origin read the phase 13 response headers.
async fn expose(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let mut response = next.run(req).await;
    if response
        .headers()
        .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    {
        response.headers_mut().insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(
                "x-lake-served-entity, x-lake-fallback-from, x-lake-trace-id, retry-after",
            ),
        );
    }
    response
}

pub(super) fn bearer(headers: &HeaderMap) -> Result<String, AiError> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .ok_or_else(|| AiError::Unauthenticated("a data token is required".into()))
}

pub(super) type JsonBody = Result<Json<Value>, axum::extract::rejection::JsonRejection>;

pub(super) fn object(body: JsonBody) -> Result<Value, AiError> {
    match body {
        Ok(Json(v)) if v.is_object() => Ok(v),
        _ => Err(AiError::Invalid(
            "INVALID_PARAMETER_VALUE: the body must be a JSON object".into(),
        )),
    }
}

fn model(body: &Value) -> Result<String, AiError> {
    body.get("model")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            AiError::Invalid("INVALID_PARAMETER_VALUE: model names the serving endpoint".into())
        })
}

async fn serve(service: &InvokeService, req: Result<InvokeRequest, AiError>) -> Response {
    let req = match req {
        Ok(r) => r,
        Err(e) => return error(e),
    };
    match service.invoke(req).await {
        Ok(Invoked::Json { status, body, meta }) => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            with_meta((status, Json(body)).into_response(), &meta)
        }
        Ok(Invoked::Stream {
            status,
            chunks,
            meta,
        }) => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            let mut response = Body::from_stream(ReceiverStream::new(chunks)).into_response();
            *response.status_mut() = status;
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/event-stream"),
            );
            with_meta(response, &meta)
        }
        Err(e) => error(e),
    }
}

/// The served entity, the fallbacks and the trace id as response headers.
pub(super) fn with_meta(mut response: Response, meta: &CallMeta) -> Response {
    let headers = response.headers_mut();
    let mut set = |name: &'static str, value: &str| {
        if let Ok(v) = HeaderValue::from_str(value) {
            headers.insert(name, v);
        }
    };
    if let Some(e) = &meta.served_entity {
        set(SERVED_ENTITY, e);
    }
    if !meta.fallback_from.is_empty() {
        set(FALLBACK_FROM, &meta.fallback_from.join(","));
    }
    if !meta.trace_id.is_empty() {
        set(TRACE_ID, &meta.trace_id);
    }
    response
}

pub(super) fn traceparent(headers: &HeaderMap) -> Option<String> {
    headers
        .get("traceparent")
        .and_then(|v| v.to_str().ok())
        .map(String::from)
}

async fn invocations(
    State(s): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: JsonBody,
) -> Response {
    let req = bearer(&headers).and_then(|token| {
        Ok(InvokeRequest {
            token,
            endpoint: name,
            route: Route::Invocations,
            body: object(body)?,
            traceparent: traceparent(&headers),
        })
    });
    serve(&s.invoke, req).await
}

fn openai(headers: &HeaderMap, body: JsonBody, route: Route) -> Result<InvokeRequest, AiError> {
    let token = bearer(headers)?;
    let body = object(body)?;
    Ok(InvokeRequest {
        token,
        endpoint: model(&body)?,
        route,
        body,
        traceparent: traceparent(headers),
    })
}

async fn chat(State(s): State<Services>, headers: HeaderMap, body: JsonBody) -> Response {
    serve(&s.invoke, openai(&headers, body, Route::Chat)).await
}

async fn embeddings(State(s): State<Services>, headers: HeaderMap, body: JsonBody) -> Response {
    serve(&s.invoke, openai(&headers, body, Route::Embeddings)).await
}

async fn query_index(
    State(s): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Result<Json<QueryBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let token = match bearer(&headers) {
        Ok(t) => t,
        Err(e) => return error(e),
    };
    let Ok(Json(b)) = body else {
        return error(AiError::Invalid(
            "INVALID_PARAMETER_VALUE: body must be {query_text | query_vector, num_results, columns?, filters?}".into(),
        ));
    };
    let q = VectorQuery {
        token,
        index: name,
        query_text: b.query_text,
        query_vector: b.query_vector,
        columns: b.columns,
        num_results: b.num_results.unwrap_or(DEFAULT_RESULTS),
        filters: b.filters,
    };
    match s.vector.query(q).await {
        Ok(a) => Json(serde_json::json!({ "columns": a.columns, "rows": a.rows })).into_response(),
        Err(e) => error(e),
    }
}

/// The UC-style error response of `e`.
pub fn error(e: AiError) -> Response {
    let (status, error_code) = match &e {
        AiError::Unauthenticated(_) => (StatusCode::UNAUTHORIZED, "UNAUTHENTICATED"),
        AiError::PermissionDenied(_) => (StatusCode::FORBIDDEN, "PERMISSION_DENIED"),
        AiError::Invalid(_) => (StatusCode::BAD_REQUEST, "INVALID_PARAMETER_VALUE"),
        AiError::NotFound(_) => (StatusCode::NOT_FOUND, "NOT_FOUND"),
        AiError::FailedPrecondition(_) => (StatusCode::BAD_REQUEST, "FAILED_PRECONDITION"),
        AiError::ResourceExhausted(_) | AiError::Limited(..) => {
            (StatusCode::TOO_MANY_REQUESTS, "RESOURCE_EXHAUSTED")
        }
        AiError::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "TEMPORARILY_UNAVAILABLE"),
    };
    // An outage's detail (a provider's transport error...) goes to the log only.
    let message = if let AiError::Unavailable(detail) = &e {
        tracing::warn!(%detail, "AI gateway call failed: dependency unavailable");
        UNAVAILABLE_MESSAGE.to_string()
    } else {
        e.to_string()
    };
    let body = ErrorBody {
        error_code,
        message,
    };
    let mut response = (status, Json(body)).into_response();
    if let AiError::Limited(_, secs) = &e {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(*secs));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_unreachable_provider_is_temporarily_unavailable_without_detail() {
        let detail = "provider: error sending request for http://10.0.0.1/v1";
        let response = error(AiError::Unavailable(detail.into()));
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error_code"], "TEMPORARILY_UNAVAILABLE");
        assert_eq!(body["message"], UNAVAILABLE_MESSAGE);
    }
}
