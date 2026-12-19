//! Calls of the managed MCP servers (phase 16): refusals that name the
//! privilege, governance by a serving endpoint, the caller's own tokens,
//! vector indexes and Q&A spaces as tools.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod mcp_support;

use mcp_support::{
    Answer, FUNCTIONS, Mcp, SQL, VECTORS, caller, denied, function, index_session, mcp,
    payload_cell, warehouse,
};
use serde_json::{Value, json};
use uuid::Uuid;

use lake_ai_gateway::application::mcp::McpSettings;
use lake_ai_gateway::domain::rows::TableKind;
use lake_ai_gateway::ports::mcp::StatementOutcome;

/// tools/call of execute_sql with `statement`.
async fn sql(m: &Mcp, path: &str, token: &str, statement: &str) -> Answer {
    m.call(
        path,
        token,
        "execute_sql",
        json!({ "statement": statement }),
    )
    .await
}

fn answer_with(m: &Mcp, outcome: StatementOutcome) {
    *m.backend.outcome.lock().unwrap() = Some(outcome);
}

fn failed(code: &str, message: &str) -> StatementOutcome {
    StatementOutcome::Failed {
        error_code: code.into(),
        message: message.into(),
    }
}

// covers("AC-AI16-24")
#[tokio::test]
async fn function_and_sql_refusals_name_the_privilege_and_run_nothing() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    let browse_only = function("cost_basis", true, json!([]), "1");
    m.backend.functions.lock().unwrap().push(browse_only);
    let (privilege, message) = denied(&m.call(FUNCTIONS, &token, "cost_basis", json!({})).await);
    assert_eq!(privilege, "EXECUTE");
    assert!(message.as_str().unwrap().contains("main.sales.cost_basis"));
    assert!(
        m.backend.statements.lock().unwrap().is_empty(),
        "nothing ran"
    );

    let (privilege, _) = denied(&sql(&m, SQL, &token, "SELECT 1").await);
    assert_eq!(privilege, "CAN_USE", "no warehouse to run on");
    warehouse(&m, "analytics", "running");
    let no_select = "PERMISSION_DENIED: you do not have SELECT on table main.hr.salaries.";
    answer_with(&m, failed("PERMISSION_DENIED", no_select));
    let (privilege, _) = denied(&sql(&m, SQL, &token, "SELECT * FROM main.hr.salaries").await);
    assert_eq!(privilege, "SELECT");
    answer_with(
        &m,
        failed(
            "INVALID_PARAMETER_VALUE",
            "a SQL warehouse runs read-only statements",
        ),
    );
    let write = sql(&m, SQL, &token, "DELETE FROM main.a.b").await;
    assert_eq!(
        write.body["result"]["isError"], true,
        "a refused write is the tool's error"
    );
}

// G1: EXECUTE is asked exactly (getEffectivePermissions), not read off
// browse_only - MANAGE alone leaves a function out of the list and refuses
// its call; an EXECUTE the catalog reports lists it.
#[tokio::test]
async fn functions_need_effective_execute_not_just_more_than_metadata() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    {
        let mut fs = m.backend.functions.lock().unwrap();
        fs.push(function("managed", false, json!([]), "1"));
        fs.push(function("granted", false, json!([]), "2"));
    }
    m.backend
        .effective
        .lock()
        .unwrap()
        .insert("main.sales.managed".into(), vec!["MANAGE".into()]);
    assert_eq!(m.tool_names(FUNCTIONS, &token).await, vec!["granted"]);
    let (privilege, message) = denied(&m.call(FUNCTIONS, &token, "managed", json!({})).await);
    assert_eq!(privilege, "EXECUTE");
    assert!(message.as_str().unwrap().contains("main.sales.managed"));
    assert!(
        m.backend.statements.lock().unwrap().is_empty(),
        "nothing ran"
    );
    warehouse(&m, "analytics", "running");
    let ok = m.call(FUNCTIONS, &token, "granted", json!({})).await;
    assert!(ok.body["error"].is_null(), "{}", ok.body);
    assert_eq!(m.backend.statements.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn index_endpoint_and_unknown_tool_refusals() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    warehouse(&m, "analytics", "running");
    *m.control.index.lock().unwrap() = Some(index_session());
    let search = json!({"query_vector": [1, 0, 0]});
    let (privilege, message) = denied(&m.call(VECTORS, &token, "chunks_idx", search).await);
    assert_eq!(privilege, "SELECT");
    assert!(message.as_str().unwrap().contains("main.docs.chunks_idx"));

    m.endpoint("gov", json!({}), false);
    let (privilege, message) =
        denied(&sql(&m, &format!("{SQL}?endpoint=gov"), &token, "SELECT 1").await);
    assert_eq!(privilege, "CAN_QUERY");
    assert!(message.as_str().unwrap().contains("gov"));
    assert!(
        m.backend.statements.lock().unwrap().is_empty(),
        "nothing ran"
    );

    let unknown = m.call(SQL, &token, "drop_everything", json!({})).await;
    assert_eq!(unknown.body["error"]["code"], -32602);
    let other = m.call(FUNCTIONS, &token, "not_there", json!({})).await;
    assert_eq!(
        other.body["error"]["message"],
        "Unknown tool: main.sales.not_there"
    );
}

/// A governing endpoint `gov` (2 calls a minute, keyword and PII
/// guardrails, inference tables) the caller may query; the warehouse
/// answers an email address.
fn governed(m: &Mcp, principal: Uuid) {
    warehouse(m, "analytics", "running");
    let rails = json!({"rate_limits": [{"key": "principal", "calls": 2}],
                       "guardrails": {"blocked_keywords": ["payroll"], "pii": "mask"}});
    let id = m.endpoint("gov", rails, true);
    m.allow(principal, "can_query", format!("serving_endpoint:{id}"));
    answer_with(
        m,
        StatementOutcome::Succeeded {
            columns: vec!["contact".into()],
            rows: vec![vec![json!("ann@example.com")]],
            truncated: false,
        },
    );
}

/// One usage report of `gov`, with the tool as the served entity.
async fn usage_was_counted(m: &Mcp) {
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let usage = m.control.usage.lock().unwrap().clone();
    assert_eq!(usage.len(), 1);
    assert_eq!(
        (usage[0].endpoint.as_str(), usage[0].status.as_str()),
        ("gov", "ok")
    );
    assert_eq!(
        usage[0].served_entity.as_deref(),
        Some("mcp:sql/execute_sql")
    );
}

// covers("AC-AI16-25")
#[tokio::test]
async fn a_governed_call_is_masked_counted_and_written_without_row_values() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (principal, token) = caller();
    governed(&m, principal);
    let ok = sql(
        &m,
        &format!("{SQL}?endpoint=gov"),
        &token,
        "SELECT contact FROM main.crm.people",
    )
    .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    let text = ok.body["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        text.contains("[REDACTED_EMAIL]") && !text.contains("ann@example.com"),
        "{text}"
    );

    let rows = m.rows.0.lock().unwrap().clone();
    let payload = rows
        .iter()
        .find(|r| r.kind == TableKind::Payload)
        .expect("a payload row");
    assert_eq!(payload.table, "main.ops.gov_payload");
    assert_eq!(
        payload_cell(payload, "served_entity").as_deref(),
        Some("mcp:sql/execute_sql")
    );
    assert_eq!(
        payload_cell(payload, "guardrail").as_deref(),
        Some("masked")
    );
    let response = payload_cell(payload, "response").unwrap();
    assert!(
        !response.contains("example.com") && !response.contains("REDACTED"),
        "no row value kept: {response}"
    );
    assert!(response.contains("row_count"));
    let span = rows
        .iter()
        .find(|r| r.kind == TableKind::Traces)
        .expect("a span");
    let attributes = payload_cell(span, "attributes").unwrap();
    assert!(
        attributes.contains("\"gen_ai.tool.name\":\"execute_sql\""),
        "{attributes}"
    );
    assert_eq!(
        payload_cell(span, "name").as_deref(),
        Some("execute_tool execute_sql")
    );

    usage_was_counted(&m).await;
}

#[tokio::test]
async fn a_governed_call_is_blocked_by_guardrails_and_rate_limited() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (principal, token) = caller();
    governed(&m, principal);
    let path = format!("{SQL}?endpoint=gov");
    let (privilege, message) = denied(&sql(&m, &path, &token, "SELECT * FROM payroll").await);
    assert_eq!(privilege, Value::Null);
    assert!(message.as_str().unwrap().contains("blocked_keywords"));
    assert_eq!(sql(&m, &path, &token, "SELECT 1").await.status, 200);
    let limited = sql(&m, &path, &token, "SELECT 2").await;
    assert_eq!(
        (limited.status, limited.body["error"]["code"].clone()),
        (429, json!(-31029))
    );
    assert!(limited.headers.get("retry-after").is_some());
    assert_eq!(
        m.backend.statements.lock().unwrap().len(),
        1,
        "blocked and limited calls never ran"
    );
}

#[tokio::test]
async fn tokens_are_the_callers_own_and_every_request_is_limited() {
    let settings = McpSettings {
        calls_per_minute: 3,
        ..McpSettings::default()
    };
    let m = mcp(settings, vec![]).await;
    let (_, data) = caller();
    m.backend
        .pats
        .lock()
        .unwrap()
        .insert("pat:acme.1.secret".into(), data);
    for _ in 0..2 {
        assert!(m.tool_names(SQL, "pat:acme.1.secret").await.is_empty());
    }
    assert_eq!(
        *m.backend.exchanges.lock().unwrap(),
        1,
        "the exchanged data token is reused"
    );
    let refused = m.rpc(SQL, "pat:unknown", "tools/list", json!({})).await;
    assert_eq!(refused.status, 401);
    let garbage = m.rpc(SQL, "not-a-token", "tools/list", json!({})).await;
    assert_eq!(garbage.status, 401);
    m.tool_names(SQL, "pat:acme.1.secret").await;
    let over = m
        .rpc(SQL, "pat:acme.1.secret", "tools/list", json!({}))
        .await;
    assert_eq!(
        (over.status, over.body["error"]["code"].clone()),
        (429, json!(-31029))
    );
}

#[tokio::test]
async fn vector_indexes_and_qa_spaces_answer_as_tools() {
    let rows = vec![
        vec![json!(1), json!("far"), json!("[0, 1, 0]")],
        vec![json!(2), json!("near"), json!("[1, 0.1, 0]")],
    ];
    let m = mcp(McpSettings::default(), rows).await;
    let (principal, token) = caller();
    *m.control.index.lock().unwrap() = Some(index_session());
    m.allow(
        principal,
        "can_select",
        format!("table:{}", Uuid::from_u128(11)),
    );
    let hits = m
        .call(
            VECTORS,
            &token,
            "chunks_idx",
            json!({"query_vector": [1, 0, 0], "num_results": 1}),
        )
        .await;
    assert_eq!(hits.status, 200, "{}", hits.body);
    assert_eq!(hits.body["result"]["structuredContent"]["rows"][0][0], 2);

    let (space, wh) = (Uuid::new_v4(), Uuid::new_v4());
    m.backend.spaces.lock().unwrap().insert(space, json!({"id": space, "caller_level": "CAN_RUN", "definition": {"title": "Sales", "warehouse_id": wh}}));
    let answer = m
        .call(
            &format!("/qa-spaces/{space}"),
            &token,
            "ask",
            json!({"question": "revenue by region"}),
        )
        .await;
    let s = &answer.body["result"]["structuredContent"];
    assert_eq!(s["trusted"], true, "{}", answer.body);
    assert!(s["sql"].as_str().unwrap().starts_with("SELECT region"));
    assert_eq!(s["warehouse_id"], wh.to_string());
    assert!(
        m.backend.statements.lock().unwrap().is_empty(),
        "the gateway never runs an answer's SQL"
    );
}

#[tokio::test]
async fn a_gateway_may_require_a_governing_endpoint() {
    let settings = McpSettings {
        require_endpoint: true,
        ..McpSettings::default()
    };
    let m = mcp(settings, vec![]).await;
    let (_, token) = caller();
    warehouse(&m, "analytics", "running");
    let a = m
        .call(SQL, &token, "execute_sql", json!({"statement": "SELECT 1"}))
        .await;
    assert_eq!(a.body["error"]["code"], -31009, "{}", a.body);
    assert!(
        a.body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("?endpoint=")
    );
}
