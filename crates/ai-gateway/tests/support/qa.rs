//! Q&A spaces' side of the fake control plane (phase 16): the AI channel's
//! qa-space-session, answering a space's definition and the level the test
//! gave the data token's principal (NOT_FOUND without one), and the fake
//! model's answer to a Q&A prompt.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};

use super::{Shared, record};

/// What the fake model answers a Q&A prompt with.
pub const QA_SQL: &str = "SELECT region, sum(amount) AS revenue FROM main.sales.orders GROUP BY 1";

/// The principal a data token names in the fakes (its last 12 characters).
pub fn principal_of(token: &str) -> String {
    format!("user-{}", &token[token.len() - 12..])
}

async fn space_session(
    State(p): State<Shared>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    record(&p, "qa-space-session", &headers, &b);
    let token = headers["authorization"].to_str().unwrap();
    let principal = principal_of(token.strip_prefix("Bearer ").unwrap());
    let plane = p.lock().unwrap();
    let id = b["id"].as_str().unwrap_or_default().to_string();
    let found = plane.spaces.get(&id).zip(plane.levels.get(&principal));
    match found {
        Some((definition, level)) => Json(json!({
            "principal": principal, "space_id": id, "level": level, "definition": definition
        }))
        .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error_code": "NOT_FOUND", "message": "NOT_FOUND: Q&A space not found"})),
        )
            .into_response(),
    }
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/internal/ai/v1/qa-space-session", post(space_session))
}

/// The fake model's answer to a Q&A prompt (non-streaming).
pub fn qa_answer(body: &Value) -> Option<Response> {
    let system = body["messages"][0]["content"].as_str()?;
    if !system.starts_with("You answer business questions") {
        return None;
    }
    let content =
        format!("```sql\n{QA_SQL}\n```\nChart: bar x=region y=revenue\nRevenue per region.");
    Some(
        Json(json!({
            "model": body["model"],
            "choices": [{"message": {"role": "assistant", "content": content}}],
            "usage": {"prompt_tokens": 50, "completion_tokens": 20}
        }))
        .into_response(),
    )
}
