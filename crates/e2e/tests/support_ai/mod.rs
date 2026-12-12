//! A fake OpenAI-compatible provider on 127.0.0.1 for the phase-10 tests:
//! chat (whole and streamed) and embeddings under `/v1`, recording the
//! Authorization header of every call.
//!
//! Embeddings are 3-dimensional and depend on the text, so similarity
//! search has a known answer: "apple" -> [1,0,0], "banana" -> [0,1,0],
//! anything else -> [0,0,1].

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub type Log = Arc<Mutex<Vec<String>>>;

pub struct Provider {
    /// The base URL to put in a connection's `base_url` option (`…/v1`).
    pub base_url: String,
    /// What it answers to chat, unique to this provider.
    pub completion: String,
    pub log: Log,
}

impl Provider {
    /// Whether a call carried this Authorization header.
    pub fn saw(&self, auth: &str) -> bool {
        self.log
            .lock()
            .map(|log| log.iter().any(|a| a == auth))
            .unwrap_or(false)
    }
}

#[derive(Clone)]
struct Ctx {
    log: Log,
    completion: String,
}

fn record(ctx: &Ctx, headers: &HeaderMap) {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    if let Ok(mut log) = ctx.log.lock() {
        log.push(auth);
    }
}

async fn chat(State(ctx): State<Ctx>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    record(&ctx, &headers);
    if body["stream"] == json!(true) {
        let sse = format!(
            "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            json!({"choices": [{"delta": {"content": ctx.completion}}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": 9}})
        );
        return ([("content-type", "text/event-stream")], sse).into_response();
    }
    Json(json!({
        "model": body["model"],
        "choices": [{"message": {"role": "assistant", "content": ctx.completion}}],
        "usage": {"prompt_tokens": 11, "completion_tokens": 7}
    }))
    .into_response()
}

fn vector(text: &str) -> Value {
    if text.contains("apple") {
        json!([1.0, 0.0, 0.0])
    } else if text.contains("banana") {
        json!([0.0, 1.0, 0.0])
    } else {
        json!([0.0, 0.0, 1.0])
    }
}

async fn embeddings(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&ctx, &headers);
    let inputs: Vec<String> = match &body["input"] {
        Value::Array(items) => items
            .iter()
            .map(|i| i.as_str().unwrap_or_default().to_string())
            .collect(),
        other => vec![other.as_str().unwrap_or_default().to_string()],
    };
    let data: Vec<Value> = inputs
        .iter()
        .enumerate()
        .map(|(i, t)| json!({"object": "embedding", "index": i, "embedding": vector(t)}))
        .collect();
    let n = u64::try_from(inputs.len()).unwrap_or(0);
    Json(
        json!({"object": "list", "data": data, "model": body["model"],
                "usage": {"prompt_tokens": n, "total_tokens": n}}),
    )
    .into_response()
}

pub async fn start() -> anyhow::Result<Provider> {
    let completion = format!("COMPLETION-{}", uuid::Uuid::new_v4().simple());
    let ctx = Ctx {
        log: Log::default(),
        completion: completion.clone(),
    };
    let app = Router::new()
        .route("/v1/chat/completions", post(chat))
        .route("/v1/embeddings", post(embeddings))
        .with_state(ctx.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(Provider {
        base_url: format!("http://{addr}/v1"),
        completion,
        log: ctx.log,
    })
}
