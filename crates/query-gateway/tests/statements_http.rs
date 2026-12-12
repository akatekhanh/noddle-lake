//! The statement routes over real HTTP: the real control channel against a
//! stand-in metastore channel, the real DuckDB engine and statement log.
//! Checks what crosses each boundary: the service token on the channel, no
//! statement text in the M1 report, and the async statement lifecycle.

#![cfg(test)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use lake_query_gateway::adapters::control::{ControlChannel, SERVICE_HEADER};
use lake_query_gateway::adapters::duckdb::DuckDbEngine;
use lake_query_gateway::adapters::history_file::HistoryFile;
use lake_query_gateway::adapters::http_statements::statements;
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::application::statements::{StatementDeps, StatementService};
use lake_query_gateway::ports::{Authorizer, AuthzError, StoreRef};
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

const KEY: &[u8] = b"statements-http-test-key-of-32-bytes!";

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn data_token(sub: Uuid, ws: Uuid) -> String {
    let claims = json!({"sub": sub, "ws": ws, "exp": now() + 300, "typ": "data", "aud": "lake-query-gateway"});
    let body = URL_SAFE_NO_PAD.encode(claims.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(KEY).unwrap();
    mac.update(body.as_bytes());
    format!(
        "{body}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}

/// Everyone holds everything but CAN_MONITOR (OpenFGA is covered by the
/// unit tests).
struct Allow;

#[async_trait::async_trait]
impl Authorizer for Allow {
    async fn is_member(&self, _: StoreRef<'_>, _: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(true)
    }
    async fn holds(
        &self,
        _: StoreRef<'_>,
        _: (Uuid, Uuid),
        relation: &str,
        _: &str,
    ) -> Result<bool, AuthzError> {
        Ok(relation != "can_monitor")
    }
}

/// What the stand-in metastore received.
#[derive(Clone, Default)]
struct Seen {
    service_tokens: Arc<Mutex<Vec<String>>>,
    reports: Arc<Mutex<Vec<Value>>>,
}

async fn session(
    State(seen): State<Seen>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Json<Value> {
    let token = headers
        .get(SERVICE_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    seen.service_tokens.lock().unwrap().push(token.to_string());
    assert!(b["statement_id"].is_string(), "{b}");
    Json(json!({
        "principal": "alice",
        "catalog_token": "job:test",
        "warehouse": { "id": b["warehouse_id"], "name": "wh", "kind": "sql_warehouse", "engine": "duckdb", "state": "running", "threads": 1, "memory_gb": 1 }
    }))
}

async fn history(State(seen): State<Seen>, Json(b): Json<Value>) -> StatusCode {
    seen.reports
        .lock()
        .unwrap()
        .extend(b["entries"].as_array().cloned().unwrap_or_default());
    StatusCode::NO_CONTENT
}

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

async fn gateway(seen: &Seen, scratch: &std::path::Path) -> String {
    let channel = Router::new()
        .route("/internal/gateway/v1/warehouse-session", post(session))
        .route("/internal/gateway/v1/query-history", post(history))
        .with_state(seen.clone());
    let metastore = serve(channel).await;
    let service = StatementService::new(StatementDeps {
        gate: TokenGate::new(KEY.to_vec()).with_bootstrap_account(true),
        authorizer: Arc::new(Allow),
        control: Arc::new(ControlChannel::new(
            reqwest::Client::new(),
            &metastore,
            KEY.to_vec(),
        )),
        engine: Arc::new(DuckDbEngine::new(
            "http://127.0.0.1:9",
            "s3://lake/",
            None,
            scratch.join("duck"),
        )),
        log: Arc::new(HistoryFile::new(scratch.join("history"))),
        clock: Arc::new(|| chrono::Utc::now().timestamp_millis()),
        ttl: Duration::from_secs(60),
    });
    serve(statements(Arc::new(service))).await
}

/// One gateway call: (status, body).
async fn call(
    method: reqwest::Method,
    url: String,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = reqwest::Client::new().request(method, url);
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    if let Some(b) = body {
        req = req.json(&b);
    }
    let r = req.send().await.unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

const SQL: &str = "SELECT * FROM (VALUES (1), (2), (3), (4), (5)) AS v(n)";

/// The final report of `id`: reported when it starts and again when it
/// ends (the metastore keeps the last), the last may trail the answer.
async fn final_report(seen: &Seen, id: &str) -> (Value, Vec<Value>) {
    for _ in 0..50 {
        let reports = seen.reports.lock().unwrap().clone();
        let last = reports
            .iter()
            .rev()
            .find(|e| e["statement_id"] == id)
            .cloned();
        if let Some(e) = last.filter(|e| e["status"] != "running") {
            return (e, reports);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{id} was never reported finished");
}

/// No token is UNAUTHORIZED; a write is INVALID_PARAMETER_VALUE.
async fn refusals(url: &str, token: &str, wh: Uuid) {
    use reqwest::Method;
    let select_one = json!({"warehouse_id": wh, "statement": "SELECT 1"});
    let (s, _) = call(Method::POST, url.to_string(), None, Some(select_one)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "no data token");
    let write = json!({"warehouse_id": wh, "statement": "CREATE TABLE t (id INT)"});
    let (s, v) = call(Method::POST, url.to_string(), Some(token), Some(write)).await;
    assert_eq!(
        (s, &v["error_code"]),
        (StatusCode::BAD_REQUEST, &json!("INVALID_PARAMETER_VALUE"))
    );
}

// covers("AC-WH-01")
#[tokio::test]
async fn a_statement_runs_is_polled_profiled_and_reported_without_its_text() {
    use reqwest::Method;
    let scratch = std::env::temp_dir().join(format!("gateway-http-{}", Uuid::new_v4()));
    let seen = Seen::default();
    let base = gateway(&seen, &scratch).await;
    let (ws, wh) = (Uuid::new_v4(), Uuid::new_v4());
    let token = data_token(Uuid::new_v4(), ws);
    let url = |p: &str| format!("{base}/api/1.0/lake/statements{p}");

    refusals(&url(""), &token, wh).await;

    let body = json!({"warehouse_id": wh, "statement": SQL, "row_limit": 3, "wait_seconds": 10});
    let (s, done) = call(Method::POST, url(""), Some(&token), Some(body)).await;
    assert_eq!(
        (s, &done["status"]),
        (StatusCode::OK, &json!("succeeded")),
        "{done}"
    );
    assert_eq!(
        (done["rows"].as_array().unwrap().len(), &done["truncated"]),
        (3, &json!(true))
    );
    let id = done["statement_id"].as_str().unwrap().to_string();
    let (_, polled) = call(Method::GET, url(&format!("/{id}")), Some(&token), None).await;
    assert_eq!(polled["status"], "succeeded");
    let (_, profile) = call(
        Method::GET,
        url(&format!("/{id}/profile")),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(profile["statement"], SQL);
    let (_, cancelled) = call(
        Method::POST,
        url(&format!("/{id}/cancel")),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(cancelled["status"], "succeeded", "already finished");
    let other = data_token(Uuid::new_v4(), ws);
    let (s, _) = call(Method::GET, url(&format!("/{id}")), Some(&other), None).await;
    assert!(s.is_client_error(), "another principal cannot read it");

    let tokens = seen.service_tokens.lock().unwrap().clone();
    assert!(tokens.iter().all(|t| !t.is_empty() && *t != token));
    let (mine, reports) = final_report(&seen, &id).await;
    assert_eq!(
        (&mine["status"], &mine["statement_kind"]),
        (&json!("succeeded"), &json!("SELECT"))
    );
    let shown = serde_json::to_string(&reports).unwrap();
    assert!(
        !shown.contains("VALUES"),
        "M1 never carries the text: {shown}"
    );
    let _ = std::fs::remove_dir_all(&scratch);
}
