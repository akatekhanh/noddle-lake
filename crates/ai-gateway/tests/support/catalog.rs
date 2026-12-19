//! The SQL assistant's side of the fake control plane (phase 15): the
//! query gateway channel's ai-functions, the AI channel's catalog-session,
//! and the catalog's getTable, listTables and getMetricView, answering
//! only for a catalog token it minted and only the tables the test lets
//! the caller see (everything else NOT_FOUND, as the catalog's browse rule
//! answers). Plus the fake provider's answer to an assistant prompt.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::collections::HashMap;

use super::{Shared, record};

/// What the fake model answers an assistant prompt with.
pub const ANSWER_SQL: &str = "SELECT customer_id, sum(amount) FROM main.sales.orders GROUP BY 1";

/// The catalog token minted for a data token (its last 12 characters).
pub fn catalog_token_for(data_token: &str) -> String {
    format!("job:caller-{}", &data_token[data_token.len() - 12..])
}

async fn ai_functions(
    State(p): State<Shared>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    record(&p, "ai-functions", &headers, &b);
    let chat = p.lock().unwrap().chat_default.clone();
    Json(json!({"chat_endpoint": chat, "embedding_endpoint": null, "task_endpoints": {}}))
        .into_response()
}

async fn catalog_session(
    State(p): State<Shared>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    record(&p, "catalog-session", &headers, &b);
    if !p.lock().unwrap().catalog_session {
        return StatusCode::NOT_FOUND.into_response();
    }
    let token = headers["authorization"].to_str().unwrap();
    let token = token.strip_prefix("Bearer ").unwrap();
    Json(json!({"principal": "ann@example.test", "catalog_token": catalog_token_for(token)}))
        .into_response()
}

/// The catalog token, when it is one this fake minted.
fn minted(p: &Shared, what: &str, headers: &HeaderMap) -> bool {
    let auth = headers
        .get("authorization")
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    record(p, what, headers, &Value::Null);
    auth.starts_with("Bearer job:caller-")
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error_code": "NOT_FOUND", "message": "NOT_FOUND: no such table"})),
    )
        .into_response()
}

async fn get_table(
    State(p): State<Shared>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !minted(&p, &format!("getTable {name}"), &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match p.lock().unwrap().tables.get(&name) {
        Some(t) => Json(t.clone()).into_response(),
        None => not_found(),
    }
}

async fn list_tables(
    State(p): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let prefix = format!("{}.{}.", q["catalog_name"], q["schema_name"]);
    if !minted(&p, &format!("listTables {prefix}"), &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    // Listed without columns, as a light listing may be.
    let tables: Vec<Value> = p
        .lock()
        .unwrap()
        .tables
        .iter()
        .filter(|(name, _)| name.starts_with(&prefix))
        .map(|(_, t)| {
            let mut t = t.clone();
            t.as_object_mut().unwrap().remove("columns");
            t
        })
        .collect();
    Json(json!({"tables": tables})).into_response()
}

async fn get_metric_view(
    State(p): State<Shared>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !minted(&p, &format!("getMetricView {name}"), &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match p.lock().unwrap().metric_views.get(&name) {
        Some(v) => Json(v.clone()).into_response(),
        None => not_found(),
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/internal/gateway/v1/ai-functions", post(ai_functions))
        .route("/internal/ai/v1/catalog-session", post(catalog_session))
        .route("/api/2.1/unity-catalog/tables", get(list_tables))
        .route("/api/2.1/unity-catalog/tables/{name}", get(get_table))
        .route(
            "/api/2.1/unity-catalog/metric-views/{name}",
            get(get_metric_view),
        )
}

/// The fake model's streamed answer to an assistant prompt: a SQL block in
/// three pieces (the fence split across them), then usage.
pub fn assistant_answer(body: &Value) -> Option<Response> {
    let system = body["messages"][0]["content"].as_str()?;
    if !system.starts_with("You are the SQL assistant") || body["stream"] != json!(true) {
        return None;
    }
    let pieces = [
        "Here it is:\n``".to_string(),
        format!("`sql\n{ANSWER_SQL}\n```"),
        "\nIt sums each customer's orders.".to_string(),
    ];
    let mut sse = String::new();
    for p in pieces {
        sse.push_str(&format!(
            "data: {}\n\n",
            json!({"choices": [{"delta": {"content": p}}]})
        ));
    }
    sse.push_str("data: {\"choices\":[],\"usage\":{\"prompt_tokens\":40,\"completion_tokens\":12}}\n\ndata: [DONE]\n\n");
    Some(([("content-type", "text/event-stream")], sse).into_response())
}
