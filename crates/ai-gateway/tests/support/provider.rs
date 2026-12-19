//! The fake OpenAI-compatible provider (axum on 127.0.0.1:0), recording
//! every request it gets.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};

use super::{COMPLETION, Log, SECRET, catalog, qa, serve};

/// A provider that echoes the key it got (a misbehaving one): the gateway
/// must redact it everywhere.
async fn provider_chat(
    State(log): State<Log>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let auth = headers["authorization"].to_str().unwrap().to_string();
    log.lock().unwrap().push(format!("{auth} {body}"));
    if let Some(answer) = catalog::assistant_answer(&body) {
        return answer;
    }
    if let Some(answer) = qa::qa_answer(&body) {
        return answer;
    }
    let echo = format!(
        "{COMPLETION} (debug {auth}) user said: {}",
        body["messages"][0]["content"]
    );
    if body["stream"] == json!(true) {
        let half = SECRET.len() / 2;
        let sse = format!(
            "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            json!({"choices": [{"delta": {"content": format!("{COMPLETION} {}", &SECRET[..half])}}]}),
            json!({"choices": [{"delta": {"content": &SECRET[half..]}}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": 9}})
        );
        return ([("content-type", "text/event-stream")], sse).into_response();
    }
    Json(json!({
        "model": body["model"],
        "choices": [{"message": {"role": "assistant", "content": echo}}],
        "usage": {"prompt_tokens": 11, "completion_tokens": 7}
    }))
    .into_response()
}

async fn provider_embeddings(
    State(log): State<Log>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let auth = headers["authorization"].to_str().unwrap().to_string();
    log.lock().unwrap().push(format!("{auth} {body}"));
    Json(
        json!({"data": [{"embedding": [1.0, 0.0, 0.0]}], "model": body["model"],
        "usage": {"prompt_tokens": 3, "completion_tokens": 0}}),
    )
    .into_response()
}

/// A provider that is down (503), for fallback.
async fn provider_down(State(log): State<Log>, Json(body): Json<Value>) -> Response {
    log.lock().unwrap().push(format!("down {body}"));
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": {"message": "overloaded"}})),
    )
        .into_response()
}

/// The fake provider's base URL (`…/v1`) and its request log; `…/down/v1`
/// always answers 503.
pub async fn provider() -> (String, Log) {
    let log = Log::default();
    let app = Router::new()
        .route("/v1/chat/completions", post(provider_chat))
        .route("/down/v1/chat/completions", post(provider_down))
        .route("/v1/embeddings", post(provider_embeddings))
        .with_state(log.clone());
    (format!("{}/v1", serve(app).await), log)
}
