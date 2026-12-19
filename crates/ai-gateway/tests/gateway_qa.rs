//! Q&A spaces (phase 16) over HTTP against the in-test fakes: the asker's
//! level from the control plane decides who may ask, curate and read; a
//! trusted query answers without a model call; any other answer is
//! grounded only in the assets the asker may browse; the gateway never
//! runs SQL; and nothing of a question, an answer or a conversation
//! reaches the control plane.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::qa::{QA_SQL, principal_of};
use support::{Harness, data_token, harness};
use uuid::Uuid;

const TRUSTED_SQL: &str =
    "SELECT region, MEASURE(total_revenue) FROM main.sales.revenue WHERE year = :year GROUP BY 1";
const QUESTION: &str = "QUESTION-which customers churned last quarter";

/// A space over orders, a metric view and a table the asker may not see.
fn space(h: &Harness, endpoint: Option<&str>) -> Uuid {
    let id = Uuid::new_v4();
    let definition = json!({
        "title": "Sales", "warehouse_id": "00000000-0000-0000-0000-0000000000aa",
        "chat_endpoint": endpoint,
        "assets": [
            {"type": "table", "full_name": "main.sales.orders"},
            {"type": "metric_view", "full_name": "main.sales.revenue"},
            {"type": "table", "full_name": "main.hr.salaries"}
        ],
        "instructions": "INSTRUCTION-fiscal years start in April",
        "trusted_queries": [{"question": "Revenue by region", "sql": TRUSTED_SQL,
            "parameters": [{"name": "year", "type": "number", "default": "2026"}]}],
        "benchmarks": [
            {"question": "What is the revenue by region?", "expected_sql": "SELECT 1"},
            {"question": "Orders per region", "expected_sql": "SELECT 2"}
        ]
    });
    h.plane
        .lock()
        .unwrap()
        .spaces
        .insert(id.to_string(), definition);
    id
}

fn seed_catalog(h: &Harness) {
    let mut p = h.plane.lock().unwrap();
    p.tables.insert(
        "main.sales.orders".into(),
        json!({"name": "orders", "catalog_name": "main", "schema_name": "sales",
               "table_type": "MANAGED", "comment": "Online orders",
               "properties": {"sample": "ROW-VALUE-alice@example.test"},
               "columns": [{"name": "region", "type_text": "STRING"},
                           {"name": "amount", "type_text": "DECIMAL(10,2)"}]}),
    );
    p.tables.insert(
        "main.sales.revenue".into(),
        json!({"name": "revenue", "catalog_name": "main", "schema_name": "sales",
               "table_type": "METRIC_VIEW", "columns": []}),
    );
    p.metric_views.insert(
        "main.sales.revenue".into(),
        json!({"full_name": "main.sales.revenue", "spec": {"source": "main.sales.orders",
            "dimensions": [{"name": "region", "expr": "region"}],
            "measures": [{"name": "total_revenue", "expr": "SUM(amount)"}]}}),
    );
}

/// A data token whose principal holds `level` on every space (and
/// CAN_QUERY on `endpoint`, when given).
fn asker(h: &Harness, level: &str, endpoint: Option<Uuid>) -> String {
    let p = Uuid::new_v4();
    if let Some(e) = endpoint {
        h.allow(p, "can_query", format!("serving_endpoint:{e}"));
    }
    let token = data_token(p, Uuid::new_v4());
    h.plane
        .lock()
        .unwrap()
        .levels
        .insert(principal_of(&token), level.into());
    token
}

async fn call(
    h: &Harness,
    method: &str,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> reqwest::Response {
    let url = format!("{}/api/1.0/ai/qa-spaces/{path}", h.gateway);
    let req = if method == "GET" {
        h.http.get(url)
    } else {
        h.http.post(url).json(&body.unwrap_or_else(|| json!({})))
    };
    req.bearer_auth(token).send().await.unwrap()
}

async fn conversation(h: &Harness, space: Uuid, token: &str) -> String {
    let r = call(h, "POST", &format!("{space}/conversations"), token, None).await;
    assert_eq!(r.status(), 201);
    r.json::<Value>().await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The SSE events of a response, as (name, data).
async fn events(r: reqwest::Response) -> Vec<(String, Value)> {
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "text/event-stream");
    let text = r.text().await.unwrap();
    text.split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .map(|block| {
            let mut lines = block.lines();
            let name = lines.next().unwrap().strip_prefix("event: ").unwrap();
            let data = lines.next().unwrap().strip_prefix("data: ").unwrap();
            (name.to_string(), serde_json::from_str(data).unwrap())
        })
        .collect()
}

fn names(all: &[(String, Value)]) -> Vec<&str> {
    all.iter().map(|(n, _)| n.as_str()).collect()
}

fn data<'a>(all: &'a [(String, Value)], name: &str) -> &'a Value {
    &all.iter().find(|(n, _)| n == name).unwrap().1
}

/// Close to the trusted question: its SQL, marked trusted, no model call.
async fn assert_trusted_answer(h: &Harness, path: &str, token: &str) {
    let r = call(
        h,
        "POST",
        path,
        token,
        Some(json!({"content": "show me revenue, by region"})),
    )
    .await;
    let all = events(r).await;
    assert_eq!(names(&all), ["status", "context", "sql", "result", "done"]);
    assert_eq!(data(&all, "context")["grounding"], "trusted");
    assert_eq!(data(&all, "context")["endpoint"], Value::Null);
    let sql = data(&all, "sql");
    assert_eq!(sql["sql"], TRUSTED_SQL);
    assert_eq!(sql["trusted"], true);
    assert_eq!(sql["trusted_question"], "Revenue by region");
    assert_eq!(sql["parameters"][0]["name"], "year");
    assert_eq!(sql["tables_used"], json!(["main.sales.revenue"]));
    let result = data(&all, "result");
    assert_eq!(result["fetch"], "browser");
    assert_eq!(
        result["warehouse_id"],
        "00000000-0000-0000-0000-0000000000aa"
    );
    assert!(h.provider_log.lock().unwrap().is_empty(), "no model call");
}

/// Any other question: the model, grounded in what the asker may browse.
async fn assert_grounded_answer(h: &Harness, path: &str, token: &str) {
    let r = call(h, "POST", path, token, Some(json!({"content": QUESTION}))).await;
    let all = events(r).await;
    assert_eq!(
        names(&all),
        [
            "status", "context", "status", "sql", "result", "chart", "done"
        ]
    );
    let context = data(&all, "context");
    assert_eq!(context["endpoint"], "qa-chat");
    assert_eq!(context["grounding"], "ok");
    assert_eq!(
        context["grounded"],
        json!(["main.sales.orders", "main.sales.revenue"]),
        "main.hr.salaries answers NOT_FOUND: left out"
    );
    assert_eq!(data(&all, "sql")["sql"], QA_SQL);
    assert_eq!(data(&all, "sql")["trusted"], false);
    assert_eq!(
        data(&all, "sql")["tables_used"],
        json!(["main.sales.orders"])
    );
    assert_eq!(
        data(&all, "chart"),
        &json!({"type": "bar", "x": "region", "y": "revenue"})
    );
    assert_eq!(data(&all, "done")["status"], "answered");
    assert_prompt_grounded(h);
}

/// The model's prompt names only what the asker may browse, with the
/// space's instructions and trusted queries as examples.
fn assert_prompt_grounded(h: &Harness) {
    let prompt = h.provider_log.lock().unwrap().join("\n");
    assert!(prompt.contains("main.sales.orders") && prompt.contains("measure total_revenue"));
    assert!(prompt.contains("INSTRUCTION-fiscal years start in April"));
    assert!(
        prompt.contains("Q: Revenue by region"),
        "trusted queries as examples"
    );
    assert!(
        !prompt.contains("main.hr.salaries"),
        "an asset the asker may not see is never named"
    );
    assert!(!prompt.contains("ROW-VALUE"));
}

// covers("AC-AI16-02")
#[tokio::test]
async fn a_trusted_query_answers_without_a_model_and_others_are_grounded_as_the_asker() {
    let h = harness(vec![]).await;
    let endpoint = h.endpoint("qa-chat", "chat", json!({}));
    seed_catalog(&h);
    let id = space(&h, Some("qa-chat"));
    let token = asker(&h, "CAN_RUN", Some(endpoint));
    let c = conversation(&h, id, &token).await;
    let path = format!("{id}/conversations/{c}/messages");

    assert_trusted_answer(&h, &path, &token).await;
    assert_grounded_answer(&h, &path, &token).await;

    // Both answers are kept with the conversation, for the asker.
    let r = call(&h, "GET", &format!("{id}/conversations/{c}"), &token, None).await;
    let kept: Value = r.json().await.unwrap();
    let messages = kept["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["trusted"], true);
    assert_eq!(messages[1]["sql"], QA_SQL);
    assert_eq!(kept["title"], "show me revenue, by region");
}

// covers("AC-AI16-03")
#[tokio::test]
async fn nothing_of_a_conversation_reaches_the_control_plane_and_no_sql_runs() {
    let h = harness(vec![]).await;
    let endpoint = h.endpoint("qa-chat", "chat", json!({}));
    seed_catalog(&h);
    let id = space(&h, Some("qa-chat"));
    let token = asker(&h, "CAN_EDIT", Some(endpoint));
    let c = conversation(&h, id, &token).await;
    let r = call(
        &h,
        "POST",
        &format!("{id}/conversations/{c}/messages"),
        &token,
        Some(json!({"content": QUESTION})),
    )
    .await;
    let all = events(r).await;
    let mid = data(&all, "done")["message_id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(
        &h,
        "POST",
        &format!("{id}/conversations/{c}/messages/{mid}/feedback"),
        &token,
        Some(json!({"rating": "down", "comment": "COMMENT-wrong join"})),
    )
    .await;
    assert_eq!(r.status(), 200);
    let seen = h.plane_seen().await;
    for secret in [
        QUESTION,
        "QUESTION-",
        "COMMENT-",
        QA_SQL,
        "Revenue per region",
        "SELECT",
    ] {
        assert!(
            !seen.contains(secret),
            "{secret} reached the control plane:\n{seen}"
        );
    }
    assert!(seen.contains("qa-space-session") && seen.contains("catalog-session"));
    assert!(seen.contains("usage"), "usage counts still go");
    assert!(
        h.engine.sql.lock().unwrap().is_empty(),
        "the gateway never runs SQL"
    );
    // The curator reads the rating in the data plane.
    let r = call(&h, "GET", &format!("{id}/feedback"), &token, None).await;
    let fb: Value = r.json().await.unwrap();
    assert_eq!(fb["feedback"][0]["rating"], "down");
    assert_eq!(fb["feedback"][0]["comment"], "COMMENT-wrong join");
    assert_eq!(fb["feedback"][0]["question"], QUESTION);
}

// covers("AC-AI16-01")
#[tokio::test]
async fn the_askers_level_decides_asking_curating_and_reading() {
    let h = harness(vec![]).await;
    let endpoint = h.endpoint("qa-chat", "chat", json!({}));
    let id = space(&h, Some("qa-chat"));
    let viewer = asker(&h, "CAN_VIEW", Some(endpoint));
    let r = call(&h, "POST", &format!("{id}/conversations"), &viewer, None).await;
    assert_eq!(r.status(), 403);
    let body: Value = r.json().await.unwrap();
    assert!(body["message"].as_str().unwrap().contains("CAN_RUN"));
    let runner = asker(&h, "CAN_RUN", Some(endpoint));
    for path in [format!("{id}/feedback")] {
        assert_eq!(call(&h, "GET", &path, &runner, None).await.status(), 403);
    }
    let r = call(&h, "POST", &format!("{id}/benchmarks/run"), &runner, None).await;
    assert_eq!(r.status(), 403);
    // A conversation is its asker's alone.
    let c = conversation(&h, id, &runner).await;
    let other = asker(&h, "CAN_MANAGE", Some(endpoint));
    let r = call(&h, "GET", &format!("{id}/conversations/{c}"), &other, None).await;
    assert_eq!(r.status(), 404);
    let r = call(&h, "GET", &format!("{id}/conversations"), &other, None).await;
    assert_eq!(r.json::<Value>().await.unwrap()["conversations"], json!([]));
    // Below CAN_VIEW the control plane answers NOT_FOUND.
    let stranger = data_token(Uuid::new_v4(), Uuid::new_v4());
    let r = call(&h, "POST", &format!("{id}/conversations"), &stranger, None).await;
    assert_eq!(r.status(), 404);
}

#[tokio::test]
async fn without_can_query_the_question_is_refused_before_any_catalog_read() {
    let h = harness(vec![]).await;
    h.endpoint("qa-chat", "chat", json!({}));
    seed_catalog(&h);
    let id = space(&h, Some("qa-chat"));
    let token = asker(&h, "CAN_RUN", None);
    let c = conversation(&h, id, &token).await;
    let r = call(
        &h,
        "POST",
        &format!("{id}/conversations/{c}/messages"),
        &token,
        Some(json!({"content": QUESTION})),
    )
    .await;
    assert_eq!(r.status(), 403);
    assert_eq!(r.headers()["content-type"], "application/json");
    let seen = h.plane_seen().await;
    assert!(!seen.contains("catalog-session"), "{seen}");
    // A trusted question still answers: no model is called.
    let r = call(
        &h,
        "POST",
        &format!("{id}/conversations/{c}/messages"),
        &token,
        Some(json!({"content": "revenue by region"})),
    )
    .await;
    assert_eq!(data(&events(r).await, "sql")["trusted"], true);
}

// covers("AC-AI16-04")
#[tokio::test]
async fn a_benchmark_run_answers_every_question_in_order_and_keeps_nothing() {
    let h = harness(vec![]).await;
    let endpoint = h.endpoint("qa-chat", "chat", json!({}));
    seed_catalog(&h);
    let id = space(&h, Some("qa-chat"));
    let curator = asker(&h, "CAN_EDIT", Some(endpoint));
    let r = call(&h, "POST", &format!("{id}/benchmarks/run"), &curator, None).await;
    assert_eq!(r.status(), 200);
    let results: Value = r.json().await.unwrap();
    let results = results["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["index"], 0);
    assert_eq!(results[0]["trusted"], true);
    assert_eq!(results[0]["generated_sql"], TRUSTED_SQL);
    assert_eq!(results[0]["expected_sql"], "SELECT 1");
    assert_eq!(results[0]["parameters"][0]["default"], "2026");
    assert_eq!(results[1]["parameters"], json!([]));
    assert_eq!(results[1]["trusted"], false);
    assert_eq!(results[1]["generated_sql"], QA_SQL);
    assert_eq!(results[1]["error_message"], Value::Null);
    let r = call(&h, "GET", &format!("{id}/conversations"), &curator, None).await;
    assert_eq!(r.json::<Value>().await.unwrap()["conversations"], json!([]));
    assert!(h.engine.sql.lock().unwrap().is_empty());
}
