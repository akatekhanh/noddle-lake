//! The AI gateway over HTTP against in-test fakes: an OpenAI-compatible
//! provider that echoes its key, a control plane that records every body
//! it receives, an in-memory OpenFGA and a fake DuckDB engine.

mod support;

use serde_json::{Value, json};
use support::{COMPLETION, PROMPT, SECRET, data_token, harness};
use uuid::Uuid;

fn chat(model: &str, stream: bool) -> Value {
    json!({"model": model, "stream": stream,
        "messages": [{"role": "user", "content": PROMPT}]})
}

fn allowed(h: &support::Harness, endpoint: Uuid) -> String {
    let (p, ws) = (Uuid::new_v4(), Uuid::new_v4());
    h.allow(p, "can_query", format!("serving_endpoint:{endpoint}"));
    data_token(p, ws)
}

#[tokio::test]
async fn chat_goes_to_the_provider_model_with_the_byok_key() {
    let h = harness(vec![]).await;
    let id = h.endpoint("chat", "chat", json!({}));
    let token = allowed(&h, id);
    let (status, body) = h
        .post("v1/chat/completions", &token, chat("chat", false))
        .await;
    assert_eq!(status, 200, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert!(
        answer["choices"][0]["message"]["content"]
            .as_str()
            .unwrap()
            .contains(COMPLETION)
    );
    let sent = h.provider_log.lock().unwrap().join("\n");
    assert!(
        sent.contains(&format!("Bearer {SECRET}")),
        "the provider gets the key"
    );
    assert!(
        sent.contains("\"model\":\"gpt-test\""),
        "the entity's provider model"
    );
    let seen = h.plane_seen().await;
    assert!(
        seen.contains("usage") && seen.contains("\"input_tokens\":11"),
        "{seen}"
    );
    assert!(
        seen.contains("service=true"),
        "every control call carries the service token"
    );
}

#[tokio::test]
async fn invocations_and_embeddings_follow_the_task() {
    let h = harness(vec![]).await;
    let id = h.endpoint("embed", "embeddings", json!({}));
    let token = allowed(&h, id);
    let (status, body) = h
        .post(
            "v1/embeddings",
            &token,
            json!({"model": "embed", "input": "hello"}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"embedding\":[1.0,0.0,0.0]"), "{body}");
    let (status, body) = h
        .post(
            "serving-endpoints/embed/invocations",
            &token,
            json!({"input": ["a"]}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(h.provider_log.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn streams_are_passed_through_with_usage_counted() {
    let h = harness(vec![]).await;
    let id = h.endpoint("chat", "chat", json!({}));
    let token = allowed(&h, id);
    let r = h
        .http
        .post(format!("{}/api/1.0/ai/v1/chat/completions", h.gateway))
        .bearer_auth(&token)
        .json(&chat("chat", true))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "text/event-stream");
    let text = r.text().await.unwrap();
    assert!(
        text.contains(COMPLETION) && text.contains("data: [DONE]"),
        "{text}"
    );
    assert!(
        !text.contains(SECRET),
        "a key split over two chunks is still redacted"
    );
    let seen = h.plane_seen().await;
    assert!(seen.contains("\"output_tokens\":9"), "{seen}");
}

// covers("AC-AI-02")
#[tokio::test]
async fn the_byok_key_never_leaves_the_data_plane() {
    let h = harness(vec![]).await;
    let id = h.endpoint("chat", "chat", json!({"payload_logging": true}));
    let token = allowed(&h, id);
    let (_, whole) = h
        .post("v1/chat/completions", &token, chat("chat", false))
        .await;
    let (_, stream) = h
        .post("v1/chat/completions", &token, chat("chat", true))
        .await;
    let (_, missing) = h
        .post("v1/chat/completions", &token, chat("nope", false))
        .await;
    assert!(
        whole.contains("[REDACTED]"),
        "the echoing provider's key is replaced: {whole}"
    );
    for text in [&whole, &stream, &missing] {
        assert!(!text.contains(SECRET), "{text}");
    }
    let seen = h.plane_seen().await;
    assert!(
        !seen.contains(SECRET),
        "nothing sent to the control plane holds the key"
    );
    let logs = read_dir_text(&h.payload_dir);
    assert!(
        !logs.is_empty() && !logs.contains(SECRET),
        "nor does the payload log"
    );
}

// covers("AC-AI-03")
#[tokio::test]
async fn prompts_and_completions_never_reach_the_control_plane() {
    let h = harness(vec![]).await;
    let id = h.endpoint("chat", "chat", json!({"payload_logging": true}));
    let token = allowed(&h, id);
    let (status, body) = h
        .post("v1/chat/completions", &token, chat("chat", false))
        .await;
    assert_eq!(status, 200);
    assert!(body.contains(COMPLETION) && body.contains(PROMPT));
    let (status, _) = h
        .post("v1/chat/completions", &token, chat("chat", true))
        .await;
    assert_eq!(status, 200);
    let seen = h.plane_seen().await;
    assert!(
        seen.contains("\"input_tokens\""),
        "only usage counts: {seen}"
    );
    assert!(
        !seen.contains(PROMPT) && !seen.contains(COMPLETION),
        "{seen}"
    );
    let logs = read_dir_text(&h.payload_dir);
    assert!(
        logs.contains(PROMPT) && logs.contains(COMPLETION),
        "payloads stay in the data plane"
    ); // Each line carries what ai.gateway_requests needs (the agent writes it).
    let first: serde_json::Value = serde_json::from_str(logs.lines().next().unwrap()).unwrap();
    for column in [
        "request_id",
        "account_id",
        "workspace_id",
        "input_tokens",
        "latency_ms",
    ] {
        assert!(first.get(column).is_some(), "{column}");
    }
    assert_eq!(first["status_code"], 200);
}

#[tokio::test]
async fn can_query_is_checked_by_the_gateway() {
    let h = harness(vec![]).await;
    h.endpoint("chat", "chat", json!({}));
    let stranger = data_token(Uuid::new_v4(), Uuid::new_v4());
    let (status, body) = h
        .post("v1/chat/completions", &stranger, chat("chat", false))
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("CAN_QUERY"));
    assert!(
        h.provider_log.lock().unwrap().is_empty(),
        "the provider was never called"
    );
    let (status, _) = h
        .post("v1/chat/completions", "not-a-token", chat("chat", false))
        .await;
    assert_eq!(status, 401);
}

// covers("AC-AI-02")
#[tokio::test]
async fn a_used_up_rate_limit_answers_429() {
    let h = harness(vec![]).await;
    let limits =
        json!({"rate_limits": [{"key": "principal", "calls": 2, "renewal_period": "minute"}]});
    let id = h.endpoint("chat", "chat", limits);
    let token = allowed(&h, id);
    for _ in 0..2 {
        let (status, _) = h
            .post("v1/chat/completions", &token, chat("chat", false))
            .await;
        assert_eq!(status, 200);
    }
    let (status, body) = h
        .post("v1/chat/completions", &token, chat("chat", false))
        .await;
    assert_eq!(status, 429, "{body}");
    assert!(body.contains("RESOURCE_EXHAUSTED"));
    assert_eq!(h.provider_log.lock().unwrap().len(), 2);
    let other = allowed(&h, id);
    let (status, _) = h
        .post("v1/chat/completions", &other, chat("chat", false))
        .await;
    assert_eq!(status, 200, "the limit is per principal");
}

#[tokio::test]
async fn guardrails_block_keywords_and_mask_personal_data() {
    let h = harness(vec![]).await;
    let rails = json!({"guardrails": {"blocked_keywords": ["IS-the-PLAN"], "pii": "none"}});
    let id = h.endpoint("guarded", "chat", rails);
    let token = allowed(&h, id);
    let (status, body) = h
        .post("v1/chat/completions", &token, chat("guarded", false))
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("blocked_keywords"));
    assert!(h.provider_log.lock().unwrap().is_empty());
    let id = h.endpoint("masked", "chat", json!({"guardrails": {"pii": "mask"}}));
    let token = allowed(&h, id);
    let body = json!({"model": "masked", "messages": [{"role": "user", "content": "mail me at ann@example.test"}]});
    let (status, answer) = h.post("v1/chat/completions", &token, body).await;
    assert_eq!(status, 200, "{answer}");
    let sent = h.provider_log.lock().unwrap().join("\n");
    assert!(
        sent.contains("[REDACTED_EMAIL]") && !sent.contains("ann@example.test"),
        "{sent}"
    );
}

fn rows() -> Vec<Vec<Value>> {
    vec![
        vec![json!(1), json!("far"), json!("[0, 1, 0]")],
        vec![json!(2), json!("near"), json!("[1, 0.1, 0]")],
    ]
}

#[tokio::test]
async fn query_text_is_embedded_and_ranked_by_cosine() {
    let h = harness(rows()).await;
    let embed = h.endpoint("embed", "embeddings", json!({}));
    let table = Uuid::new_v4();
    h.index(table, Some("embed"));
    let (p, ws) = (Uuid::new_v4(), Uuid::new_v4());
    h.allow(p, "can_select", format!("table:{table}"));
    h.allow(p, "can_query", format!("serving_endpoint:{embed}"));
    let token = data_token(p, ws);
    let q = json!({"query_text": "hello", "num_results": 1, "filters": {"id": 2}});
    let (status, body) = h
        .post("vector-search/indexes/main.docs.idx/query", &token, q)
        .await;
    assert_eq!(status, 200, "{body}");
    let a: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(a["columns"], json!(["id", "body", "score"]));
    assert_eq!(a["rows"][0][1], "near");
    let sql = h.engine.sql.lock().unwrap().join("\n");
    assert!(
        sql.contains("\"lake_main\".\"docs\".\"idx\" WHERE \"id\" = 2"),
        "{sql}"
    );
}

// covers("AC-AI-04")
#[tokio::test]
async fn an_index_query_needs_select_on_the_index_table() {
    let h = harness(rows()).await;
    let table = Uuid::new_v4();
    h.index(table, None);
    let token = data_token(Uuid::new_v4(), Uuid::new_v4());
    let q = json!({"query_vector": [1, 0, 0], "num_results": 5});
    let (status, body) = h
        .post("vector-search/indexes/main.docs.idx/query", &token, q)
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("SELECT"));
    assert!(
        h.engine.sql.lock().unwrap().is_empty(),
        "the table was never read"
    );
}

#[tokio::test]
async fn vector_indexes_check_dimensions_and_result_counts() {
    let h = harness(rows()).await;
    let table = Uuid::new_v4();
    h.index(table, None);
    let p = Uuid::new_v4();
    h.allow(p, "can_select", format!("table:{table}"));
    let token = data_token(p, Uuid::new_v4());
    let path = "vector-search/indexes/main.docs.idx/query";
    let (status, _) = h
        .post(
            path,
            &token,
            json!({"query_vector": [1, 0], "num_results": 5}),
        )
        .await;
    assert_eq!(status, 400, "wrong dimension");
    let (status, _) = h
        .post(
            path,
            &token,
            json!({"query_vector": [1, 0, 0], "num_results": 101}),
        )
        .await;
    assert_eq!(status, 400, "too many results");
    let (status, body) = h
        .post(
            path,
            &token,
            json!({"query_vector": [1, 0, 0], "num_results": 5}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"columns\":[\"id\",\"score\"]"), "{body}");
}

fn read_dir_text(dir: &std::path::Path) -> String {
    let mut out = String::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            out.push_str(&read_dir_text(&path));
        } else {
            out.push_str(&std::fs::read_to_string(path).unwrap_or_default());
        }
    }
    out
}
