//! Phase 13 over HTTP against the in-test fakes: rate limits answer 429
//! with Retry-After, a failing entity falls back to the next with the
//! answering one in the headers and usage, inference rows and the gateway's
//! span are queued for the endpoint's tables, and OTLP spans go in and come
//! back out through the traces table as the caller.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use lake_ai_gateway::domain::rows::{Cell, TableKind};
use serde_json::{Value, json};
use support::{PROMPT, SECRET, data_token, harness};
use uuid::Uuid;

fn chat(model: &str) -> Value {
    json!({"model": model, "messages": [{"role": "user", "content": PROMPT}]})
}

fn allowed(h: &support::Harness, endpoint: Uuid) -> (Uuid, String) {
    let (p, ws) = (Uuid::new_v4(), Uuid::new_v4());
    h.allow(p, "can_query", format!("serving_endpoint:{endpoint}"));
    (p, data_token(p, ws))
}

fn inference() -> Value {
    json!({"payload_table": "main.ai.chat_payload", "traces_table": "main.ai.chat_traces",
           "catalog_token": "job:creator-token"})
}

async fn send(h: &support::Harness, token: &str, body: Value) -> reqwest::Response {
    h.http
        .post(format!("{}/api/1.0/ai/v1/chat/completions", h.gateway))
        .bearer_auth(token)
        .header(
            "traceparent",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
        )
        .json(&body)
        .send()
        .await
        .unwrap()
}

// covers("AC-AI13-01")
#[tokio::test]
async fn a_group_limit_answers_429_with_retry_after() {
    let h = harness(vec![]).await;
    let id = h.endpoint(
        "chat",
        "chat",
        json!({"rate_limits": [{"key": "group", "principal": "analysts", "calls": 1}],
               "groups": ["analysts"]}),
    );
    let (_, token) = allowed(&h, id);
    assert_eq!(send(&h, &token, chat("chat")).await.status(), 200);
    let refused = send(&h, &token, chat("chat")).await;
    assert_eq!(refused.status(), 429);
    assert_eq!(refused.headers()["retry-after"], "60");
    let body: Value = refused.json().await.unwrap();
    assert_eq!(body["error_code"], "RESOURCE_EXHAUSTED");
    assert!(h.plane_seen().await.contains("rate_limited"));
}

// covers("AC-AI13-02")
#[tokio::test]
async fn a_503_falls_back_to_the_next_entity_named_in_headers_and_usage() {
    let h = harness(vec![]).await;
    let id = h.endpoint(
        "chat",
        "chat",
        json!({
            "served_entities": [
                {"name": "flaky-one", "entity_name": "flaky",
                 "external_model": {"provider_model": "gpt-down", "task": "chat"}},
                {"name": "steady", "entity_name": "openai",
                 "external_model": {"provider_model": "gpt-test", "task": "chat"}}],
            "traffic": [{"served_entity": "flaky-one", "percentage": 100},
                        {"served_entity": "steady", "percentage": 0}],
            "fallback": ["steady"]
        }),
    );
    let (_, token) = allowed(&h, id);
    let r = send(&h, &token, chat("chat")).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["x-lake-served-entity"], "steady");
    assert_eq!(r.headers()["x-lake-fallback-from"], "flaky-one");
    assert_eq!(
        r.headers()["x-lake-trace-id"],
        "4bf92f3577b34da6a3ce929d0e0e4736"
    );
    let sent = h.provider_log.lock().unwrap().join("\n");
    assert!(
        sent.contains("down ") && sent.contains("gpt-test"),
        "{sent}"
    );
    let seen = h.plane_seen().await;
    assert!(seen.contains("\"served_entity\":\"steady\""), "{seen}");
}

// covers("AC-AI13-03")
#[tokio::test]
async fn every_request_lands_as_a_payload_row_and_a_gateway_span() {
    let h = harness(vec![]).await;
    let id = h.endpoint(
        "chat",
        "chat",
        json!({"inference": inference(),
               "guardrails": {"blocked_keywords": ["forbidden"], "pii": "none"}}),
    );
    let (_, token) = allowed(&h, id);
    assert_eq!(send(&h, &token, chat("chat")).await.status(), 200);
    let blocked = send(&h, &token, chat("forbidden")).await;
    assert_eq!(blocked.status(), 404, "the model names no endpoint");
    let mut body = chat("chat");
    body["messages"][0]["content"] = json!("tell me the forbidden plan");
    assert_eq!(send(&h, &token, body).await.status(), 403);
    let rows = h.rows.0.lock().unwrap().clone();
    let payload: Vec<_> = rows
        .iter()
        .filter(|r| r.kind == TableKind::Payload)
        .collect();
    let spans: Vec<_> = rows
        .iter()
        .filter(|r| r.kind == TableKind::Traces)
        .collect();
    assert_eq!(
        (payload.len(), spans.len()),
        (2, 2),
        "one row and one span per request"
    );
    assert!(
        payload
            .iter()
            .all(|r| r.table == "main.ai.chat_payload" && r.token == "job:creator-token")
    );
    let cell = |r: &lake_ai_gateway::ports::LakeRow, name: &str| {
        r.cells.iter().find(|(c, _)| *c == name).unwrap().1.clone()
    };
    assert_eq!(cell(payload[0], "status"), Cell::Text(Some("ok".into())));
    assert_eq!(
        cell(payload[0], "guardrail"),
        Cell::Text(Some("passed".into()))
    );
    assert_eq!(
        cell(payload[1], "guardrail"),
        Cell::Text(Some("blocked_input".into()))
    );
    assert_eq!(cell(payload[0], "input_tokens"), Cell::Int(Some(11)));
    let Cell::Text(Some(response)) = cell(payload[0], "response") else {
        panic!("a response is kept");
    };
    assert!(
        !response.contains(SECRET),
        "the key is redacted in the table too"
    );
    assert_eq!(
        cell(spans[0], "parent_span_id"),
        Cell::Text(Some("00f067aa0ba902b7".into()))
    );
    assert_eq!(cell(spans[0], "source"), Cell::Text(Some("gateway".into())));
    // M2: nothing of the payload reaches the control plane.
    assert!(!h.plane_seen().await.contains(PROMPT));
}

fn otlp() -> Value {
    json!({"resourceSpans": [{"resource": {"attributes": [
        {"key": "service.name", "value": {"stringValue": "rag-app"}}]},
        "scopeSpans": [{"spans": [
            {"traceId": "5b8efff798038103d269b633813fc60c", "spanId": "eee19b7ec3c1b174",
             "name": "retrieve", "kind": 1, "startTimeUnixNano": "1700000000000000000",
             "endTimeUnixNano": "1700000000500000000"},
            {"traceId": "nope", "spanId": "x", "name": "bad", "startTimeUnixNano": "1"}]}]}]})
}

async fn export(h: &support::Harness, url: &str, token: &str) -> reqwest::Response {
    let r = h.http.post(url).bearer_auth(token).json(&otlp()).send();
    r.await.unwrap()
}

// covers("AC-AI13-04")
#[tokio::test]
async fn otlp_spans_go_in_and_traces_read_back_as_the_caller() {
    let h = harness(vec![vec![
        json!("5b8efff798038103d269b633813fc60c"),
        json!(1_700_000_000_000_000_i64),
        json!(1_700_000_000_500_000_i64),
        json!(2),
        json!(0),
        json!("retrieve"),
        json!("ann@example.test"),
        json!("client"),
    ]])
    .await;
    let id = h.endpoint("chat", "chat", json!({"inference": inference()}));
    let (p, token) = allowed(&h, id);
    let url = format!("{}/api/1.0/ai/serving-endpoints/chat/traces", h.gateway);
    let r = export(&h, &url, &token).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["partialSuccess"]["rejectedSpans"], 1);
    let rows = h.rows.0.lock().unwrap().clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].table, "main.ai.chat_traces");
    // Reading needs SELECT on the traces table, as the caller.
    let table = Uuid::new_v4();
    h.plane.lock().unwrap().traces = Some(json!({
        "principal": "ann@example.test", "endpoint_id": id, "traces_table": "main.ai.chat_traces",
        "traces_table_id": table, "catalog_token": "job:caller-token"}));
    let list = |t: &str| {
        h.http
            .get(format!("{url}?max_results=5"))
            .bearer_auth(t.to_string())
            .send()
    };
    assert_eq!(list(&token).await.unwrap().status(), 403);
    h.allow(p, "can_select", format!("table:{table}"));
    let r = list(&token).await.unwrap();
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    assert_eq!(
        body["traces"][0]["trace_id"],
        "5b8efff798038103d269b633813fc60c"
    );
    assert_eq!(body["traces"][0]["duration_ms"], 500.0);
    let sql = h.engine.sql.lock().unwrap().join("\n");
    assert!(
        sql.contains("\"ai\".\"chat_traces\"") && sql.contains("LIMIT 5"),
        "{sql}"
    );
    let bad = h
        .http
        .get(format!("{url}/not-a-trace"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);
}

#[tokio::test]
async fn without_an_inference_table_traces_are_a_failed_precondition() {
    let h = harness(vec![]).await;
    let id = h.endpoint("chat", "chat", json!({}));
    let (_, token) = allowed(&h, id);
    let url = format!("{}/api/1.0/ai/serving-endpoints/chat/traces", h.gateway);
    let r = h
        .http
        .post(&url)
        .bearer_auth(&token)
        .json(&otlp())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error_code"], "FAILED_PRECONDITION");
    let r = h.http.get(&url).bearer_auth(&token).send().await.unwrap();
    assert_eq!(r.status(), 400, "no traces table to read");
    let protobuf = h
        .http
        .post(&url)
        .bearer_auth(&token)
        .header("content-type", "application/x-protobuf")
        .body(vec![1u8, 2, 3])
        .send()
        .await
        .unwrap();
    assert_eq!(protobuf.status(), 400);
}
