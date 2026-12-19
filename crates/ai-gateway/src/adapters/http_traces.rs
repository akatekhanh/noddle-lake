//! HTTP of the trace operations (phase 13): exportServingEndpointTraces
//! (OTLP/HTTP JSON in, ExportTraceServiceResponse out),
//! listServingEndpointTraces and getServingEndpointTrace.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::http::{Services, bearer, error};
use crate::application::traces::TraceQuery;
use crate::domain::AiError;

/// Most bytes of one export body.
const MAX_EXPORT_BYTES: usize = 16 << 20;

/// listServingEndpointTraces query parameters.
#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub max_results: Option<u32>,
    pub errors_only: Option<bool>,
}

fn json_body(headers: &HeaderMap, body: &Bytes) -> Result<Value, AiError> {
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.trim_start().starts_with("application/json"));
    if !json {
        return Err(AiError::Invalid(
            "INVALID_PARAMETER_VALUE: only OTLP/HTTP JSON (Content-Type application/json) is accepted"
                .into(),
        ));
    }
    if body.len() > MAX_EXPORT_BYTES {
        return Err(AiError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: an export is at most {MAX_EXPORT_BYTES} bytes"
        )));
    }
    serde_json::from_slice(body)
        .map_err(|_| AiError::Invalid("INVALID_PARAMETER_VALUE: the body is not JSON".into()))
}

pub(super) async fn export(
    State(s): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let run = async {
        let token = bearer(&headers)?;
        let body = json_body(&headers, &body)?;
        s.traces.export(&token, &name, &body).await
    };
    match run.await {
        Ok(0) => Json(json!({})).into_response(),
        Ok(rejected) => Json(json!({"partialSuccess": {
            "rejectedSpans": rejected,
            "errorMessage": "spans with malformed ids or times, or past the per-export cap, were rejected"
        }}))
        .into_response(),
        Err(e) => error(e),
    }
}

pub(super) async fn list(
    State(s): State<Services>,
    Path(name): Path<String>,
    headers: HeaderMap,
    params: Result<Query<ListParams>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let token = match bearer(&headers) {
        Ok(t) => t,
        Err(e) => return error(e),
    };
    let Ok(Query(p)) = params else {
        return error(AiError::Invalid(
            "INVALID_PARAMETER_VALUE: start_time, end_time and max_results are integers".into(),
        ));
    };
    let q = TraceQuery {
        token,
        endpoint: name,
        start_time: p.start_time,
        end_time: p.end_time,
        max_results: p.max_results,
        errors_only: p.errors_only.unwrap_or(false),
    };
    match s.traces.list(q).await {
        Ok(traces) => Json(json!({ "traces": traces })).into_response(),
        Err(e) => error(e),
    }
}

pub(super) async fn trace(
    State(s): State<Services>,
    Path((name, trace_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let token = match bearer(&headers) {
        Ok(t) => t,
        Err(e) => return error(e),
    };
    match s.traces.get(&token, &name, &trace_id).await {
        Ok(spans) => Json(json!({ "trace_id": trace_id.to_ascii_lowercase(), "spans": spans }))
            .into_response(),
        Err(e) => error(e),
    }
}
