//! The SQL assistant (phase 15) over HTTP against the in-test fakes: the
//! prompt is grounded only in what the catalog shows the caller (through a
//! catalog token for the caller, never with row values), the answer streams
//! back as SSE ending with the SQL and the tables it reads, the call goes
//! through CAN_QUERY and the rate limits like any other, and nothing is run.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::catalog::{ANSWER_SQL, catalog_token_for};
use support::{Harness, data_token, harness};
use uuid::Uuid;

fn allowed(h: &Harness, endpoint: Uuid) -> String {
    let (p, ws) = (Uuid::new_v4(), Uuid::new_v4());
    h.allow(p, "can_query", format!("serving_endpoint:{endpoint}"));
    data_token(p, ws)
}

/// The catalog as the caller sees it: orders and a metric view over it in
/// main.sales; main.hr.salaries exists but is not browsable (absent here,
/// so NOT_FOUND).
fn seed_catalog(h: &Harness) {
    let mut p = h.plane.lock().unwrap();
    p.tables.insert(
        "main.sales.orders".into(),
        json!({
            "name": "orders", "catalog_name": "main", "schema_name": "sales",
            "table_type": "MANAGED", "comment": "Online orders", "owner": "ann",
            "storage_location": "s3://lake/secret-location",
            "properties": {"sample.customer": "ROW-VALUE-alice@example.test"},
            "columns": [
                {"name": "customer_id", "type_text": "BIGINT"},
                {"name": "amount", "type_text": "DECIMAL(10,2)", "comment": "Gross amount"}
            ]
        }),
    );
    p.tables.insert(
        "main.sales.revenue".into(),
        json!({"name": "revenue", "catalog_name": "main", "schema_name": "sales",
               "table_type": "METRIC_VIEW", "columns": []}),
    );
    p.metric_views.insert(
        "main.sales.revenue".into(),
        json!({"full_name": "main.sales.revenue", "spec": {
            "version": "1", "source": "main.sales.orders", "filter": "region = 'ROW-VALUE-eu'",
            "dimensions": [{"name": "customer", "expr": "customer_id"}],
            "measures": [{"name": "total_revenue", "expr": "SUM(amount)"}]}}),
    );
}

async fn ask(h: &Harness, token: &str, body: Value) -> reqwest::Response {
    h.http
        .post(format!("{}/api/1.0/ai/assistant/chat", h.gateway))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .unwrap()
}

/// The SSE events of a response, as (name, data).
async fn events(r: reqwest::Response) -> Vec<(String, Value)> {
    let text = r.text().await.unwrap();
    text.split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .map(|block| {
            let name = block
                .lines()
                .next()
                .unwrap()
                .strip_prefix("event: ")
                .unwrap();
            let data = block
                .lines()
                .nth(1)
                .unwrap()
                .strip_prefix("data: ")
                .unwrap();
            (name.to_string(), serde_json::from_str(data).unwrap())
        })
        .collect()
}

fn streamed(all: &[(String, Value)]) -> String {
    all.iter()
        .filter(|(n, _)| n == "delta")
        .map(|(_, d)| d["text"].as_str().unwrap())
        .collect()
}

// covers("AC-AI15-11")
#[tokio::test]
async fn the_prompt_is_grounded_only_in_metadata_the_caller_may_browse() {
    let h = harness(vec![]).await;
    let id = h.endpoint("assistant-chat", "chat", json!({}));
    h.plane.lock().unwrap().chat_default = Some("assistant-chat".into());
    seed_catalog(&h);
    let token = allowed(&h, id);
    let question = "QUESTION-top customers by revenue";
    let r = ask(
        &h,
        &token,
        json!({"mode": "generate", "question": question,
               "context": {"catalog": "main", "schema": "sales", "tables": ["main.hr.salaries"]}}),
    )
    .await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "text/event-stream");
    assert!(r.headers().contains_key("x-lake-trace-id"));
    let all = events(r).await;
    let (first, context) = &all[0];
    assert_eq!(first, "context");
    assert_eq!(context["endpoint"], "assistant-chat");
    assert_eq!(context["grounding"], "ok");
    assert_eq!(
        context["grounded"],
        json!(["main.sales.orders", "main.sales.revenue"])
    );
    assert!(streamed(&all).contains(ANSWER_SQL));
    let (last, done) = all.last().unwrap();
    assert_eq!(last, "done");
    assert_eq!(done["sql"], ANSWER_SQL);
    assert_eq!(done["tables_used"], json!(["main.sales.orders"]));
    assert!(done["explanation"].as_str().unwrap().contains("sums each"));

    // What reached the model: names, types, comments and metric view fields.
    let prompt = h.provider_log.lock().unwrap().join("\n");
    assert!(prompt.contains("main.sales.orders (MANAGED): Online orders"));
    assert!(prompt.contains("amount DECIMAL(10,2) -- Gross amount"));
    assert!(prompt.contains("measure total_revenue = SUM(amount)"));
    assert!(prompt.contains(question));
    // Never the table the caller may not browse, row values or locations.
    for hidden in ["salaries", "ROW-VALUE", "s3://", "secret-location"] {
        assert!(!prompt.contains(hidden), "{hidden} reached the prompt");
    }
    // The catalog was read as the caller, with the caller's catalog token.
    let plane = h.plane_seen().await;
    let reads: Vec<&str> = plane.lines().filter(|l| l.starts_with("get")).collect();
    assert!(
        reads
            .iter()
            .any(|l| l.starts_with("getTable main.hr.salaries"))
    );
    let expected = format!("Bearer {}", catalog_token_for(&token));
    assert!(reads.iter().all(|l| l.contains(&expected)), "{reads:?}");
    // M2: the control plane got names and counts, never the prompt or answer.
    assert!(!plane.contains("QUESTION") && !plane.contains("customer_id, sum"));
    assert!(plane.contains("usage service=true"));
    // The assistant never runs SQL.
    assert!(h.engine.sql.lock().unwrap().is_empty());
}

// covers("AC-AI15-12")
#[tokio::test]
async fn refusals_come_before_the_stream_as_access_cues() {
    let h = harness(vec![]).await;
    let id = h.endpoint(
        "assistant-chat",
        "chat",
        json!({"rate_limits": [{"key": "principal", "calls": 1, "renewal_period": "minute"}]}),
    );
    let token = allowed(&h, id);
    let generate = json!({"mode": "generate", "question": "count orders"});

    assert_eq!(ask(&h, "not-a-token", generate.clone()).await.status(), 401);
    let no_default = ask(&h, &token, generate.clone()).await;
    assert_eq!(no_default.status(), 400);
    let body: Value = no_default.json().await.unwrap();
    assert_eq!(body["error_code"], "FAILED_PRECONDITION");
    assert!(body["message"].as_str().unwrap().contains("chat default"));

    let bad = ask(&h, &token, json!({"mode": "run", "sql": "select 1"})).await;
    assert_eq!(bad.status(), 400);
    let no_sql = ask(
        &h,
        &token,
        json!({"mode": "fix", "endpoint": "assistant-chat"}),
    )
    .await;
    assert_eq!(no_sql.status(), 400);

    let stranger = data_token(Uuid::new_v4(), Uuid::new_v4());
    let mut named = generate.clone();
    named["endpoint"] = json!("assistant-chat");
    let denied = ask(&h, &stranger, named.clone()).await;
    assert_eq!(denied.status(), 403);
    let body: Value = denied.json().await.unwrap();
    assert_eq!(body["error_code"], "PERMISSION_DENIED");
    assert!(body["message"].as_str().unwrap().contains("CAN_QUERY"));
    assert!(h.provider_log.lock().unwrap().is_empty(), "no model call");
    assert!(
        !h.plane_seen().await.contains("catalog-session"),
        "a refused caller costs no catalog read"
    );

    assert_eq!(ask(&h, &token, named.clone()).await.status(), 200);
    let limited = ask(&h, &token, named).await;
    assert_eq!(limited.status(), 429);
    assert!(limited.headers().contains_key("retry-after"));
}

#[tokio::test]
async fn without_a_catalog_session_the_answer_is_ungrounded() {
    let h = harness(vec![]).await;
    let id = h.endpoint("assistant-chat", "chat", json!({}));
    seed_catalog(&h);
    h.plane.lock().unwrap().catalog_session = false;
    let token = allowed(&h, id);
    let r = ask(
        &h,
        &token,
        json!({"mode": "fix", "endpoint": "assistant-chat", "sql": "selec * from orders",
               "error_message": "Parser Error: syntax error at or near \"selec\"",
               "context": {"catalog": "main", "schema": "sales"}}),
    )
    .await;
    assert_eq!(r.status(), 200);
    let all = events(r).await;
    assert_eq!(all[0].1["grounding"], "unavailable");
    assert_eq!(all[0].1["grounded"], json!([]));
    let prompt = h.provider_log.lock().unwrap().join("\n");
    assert!(prompt.contains("no table metadata") && prompt.contains("syntax error at or near"));
    assert!(!prompt.contains("Online orders"));
    let (_, done) = all.last().unwrap();
    assert_eq!(done["sql"], ANSWER_SQL);
    assert_eq!(done["tables_used"], json!([]), "nothing was grounded");
}

#[tokio::test]
async fn explain_grounds_the_tables_the_sql_reads() {
    let h = harness(vec![]).await;
    let id = h.endpoint("assistant-chat", "chat", json!({}));
    seed_catalog(&h);
    let token = allowed(&h, id);
    let r = ask(
        &h,
        &token,
        json!({"mode": "explain", "endpoint": "assistant-chat",
               "sql": "select * from orders o join hr.salaries s on o.customer_id = s.id",
               "context": {"catalog": "main", "schema": "sales"}}),
    )
    .await;
    let all = events(r).await;
    assert_eq!(all[0].1["grounded"], json!(["main.sales.orders"]));
    let plane = h.plane_seen().await;
    assert!(
        !plane.contains("listTables"),
        "explain reads only what the SQL names"
    );
    assert_eq!(all.last().unwrap().0, "done");
}
