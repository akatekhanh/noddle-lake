//! The managed MCP servers (phase 16) over HTTP: protocol conformance,
//! security-trimmed tool lists and function calls as the caller.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod mcp_support;

use mcp_support::{
    Answer, FUNCTIONS, Mcp, ORIGIN, SQL, VECTORS, caller, function, mcp, modern, net_price,
    warehouse,
};
use serde_json::{Value, json};
use uuid::Uuid;

use lake_ai_gateway::application::mcp::McpSettings;
use lake_ai_gateway::domain::mcp::protocol::{LEGACY, MODERN};

/// The answer's HTTP status and JSON-RPC error code.
fn status_and_code(a: &Answer) -> (u16, Value) {
    (a.status, a.body["error"]["code"].clone())
}

/// A current-revision request with matching MCP headers (`name`: Mcp-Name).
async fn modern_post(
    m: &Mcp,
    token: &str,
    method: &str,
    name: Option<&str>,
    params: Value,
) -> Answer {
    let mut headers = vec![("mcp-protocol-version", MODERN), ("mcp-method", method)];
    if let Some(n) = name {
        headers.push(("mcp-name", n));
    }
    m.post(SQL, Some(token), &headers, &modern(method, params))
        .await
}

#[tokio::test]
async fn a_handshake_client_initializes_without_a_session() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    let hello = json!({"protocolVersion": LEGACY[0], "capabilities": {}, "clientInfo": {"name": "c", "version": "1"}});
    let init = m.rpc(SQL, &token, "initialize", hello).await;
    assert_eq!(init.status, 200, "{}", init.body);
    assert_eq!(init.body["result"]["protocolVersion"], LEGACY[0]);
    assert_eq!(
        init.body["result"]["capabilities"]["tools"]["listChanged"],
        false
    );
    assert!(
        init.headers.get("mcp-session-id").is_none(),
        "no session is minted"
    );
    let note = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    let note = m.post(SQL, Some(&token), &[], note).await;
    assert_eq!((note.status, note.body.clone()), (202, Value::Null));
    let legacy_nf = m.rpc(SQL, &token, "prompts/list", json!({})).await;
    assert_eq!(status_and_code(&legacy_nf), (200, json!(-32601)));
}

// covers("AC-AI16-21")
#[tokio::test]
async fn current_revision_requests_are_checked_against_their_headers() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    let list = modern_post(&m, &token, "tools/list", None, json!({})).await;
    assert_eq!(list.status, 200, "{}", list.body);
    assert_eq!(list.body["id"], "m1");
    assert_eq!(list.body["result"]["resultType"], "complete");
    let info = &list.body["result"]["_meta"]["io.modelcontextprotocol/serverInfo"];
    assert_eq!(info["name"], "lake-ai-gateway");
    let d = modern_post(&m, &token, "server/discover", None, json!({})).await;
    assert_eq!(d.body["result"]["supportedVersions"][0], MODERN);
    let args = json!({"name": "execute_sql", "arguments": {}});
    let mismatch = modern_post(&m, &token, "tools/call", Some("other"), args).await;
    assert_eq!(status_and_code(&mismatch), (400, json!(-32020)));
    let old = [("mcp-protocol-version", "1999-01-01")];
    let body = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
    let unsupported = m.post(SQL, Some(&token), &old, body).await;
    assert_eq!(status_and_code(&unsupported), (400, json!(-32022)));
    assert_eq!(unsupported.body["error"]["data"]["supported"][0], MODERN);
    let nf = modern_post(&m, &token, "prompts/list", None, json!({})).await;
    assert_eq!(status_and_code(&nf), (404, json!(-32601)));
}

#[tokio::test]
async fn the_transport_refuses_bad_bodies_anonymous_callers_and_foreign_origins() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    let parse = m.post(SQL, Some(&token), &[], "{oops").await;
    assert_eq!(status_and_code(&parse), (400, json!(-32700)));
    let body = r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#;
    let anonymous = m.post(SQL, None, &[], body).await;
    assert_eq!(status_and_code(&anonymous), (401, json!(-31001)));
    assert!(anonymous.headers.get("www-authenticate").is_some());
    let get = m.http.get(format!("{}{SQL}", m.url)).send().await.unwrap();
    assert_eq!(get.status(), 405, "no server-initiated stream");
    let ping = r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#;
    let evil = m
        .post(
            SQL,
            Some(&token),
            &[("origin", "http://evil.example")],
            ping,
        )
        .await;
    assert_eq!(evil.status, 403);
    let console = m.post(SQL, Some(&token), &[("origin", ORIGIN)], ping).await;
    assert_eq!(console.status, 200, "{}", console.body);
}

// covers("AC-AI16-22")
#[tokio::test]
async fn tools_list_holds_only_what_the_caller_may_run() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    {
        let mut fs = m.backend.functions.lock().unwrap();
        fs.push(net_price());
        fs.push(function("cost_basis", true, json!([]), "1"));
        let mut elsewhere = function("other", false, json!([]), "1");
        elsewhere["schema_name"] = json!("hr");
        fs.push(elsewhere);
    }
    assert_eq!(
        m.tool_names(FUNCTIONS, &token).await,
        vec!["net_price"],
        "browse-only and other schemas are left out"
    );
    let listed = m.rpc(FUNCTIONS, &token, "tools/list", json!({})).await;
    let tool = &listed.body["result"]["tools"][0];
    assert_eq!(tool["inputSchema"]["properties"]["price"]["type"], "number");
    assert_eq!(
        tool["description"],
        "net_price of an order (SQL function main.sales.net_price, returns DOUBLE)"
    );

    m.backend.indexes.lock().unwrap().extend([
        json!({"name": "main.docs.chunks_idx", "endpoint_name": "e", "source_table": "main.docs.chunks", "status": "ONLINE"}),
        json!({"name": "main.hr.people_idx", "endpoint_name": "e", "source_table": "main.hr.people", "status": "ONLINE"}),
    ]);
    assert_eq!(m.tool_names(VECTORS, &token).await, vec!["chunks_idx"]);

    assert!(
        m.tool_names(SQL, &token).await.is_empty(),
        "no warehouse the caller may use"
    );
    warehouse(&m, "analytics", "running");
    assert_eq!(m.tool_names(SQL, &token).await, vec!["execute_sql"]);

    let (viewed, run) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, level) in [(viewed, "CAN_VIEW"), (run, "CAN_RUN")] {
        m.backend.spaces.lock().unwrap().insert(id, json!({"id": id, "caller_level": level, "definition": {"title": "Sales", "description": "Revenue questions"}}));
    }
    assert!(
        m.tool_names(&format!("/qa-spaces/{viewed}"), &token)
            .await
            .is_empty(),
        "CAN_VIEW may not ask"
    );
    assert_eq!(
        m.tool_names(&format!("/qa-spaces/{run}"), &token).await,
        vec!["ask"]
    );
    assert!(
        m.tool_names(&format!("/qa-spaces/{}", Uuid::new_v4()), &token)
            .await
            .is_empty()
    );
}

// covers("AC-AI16-23")
#[tokio::test]
async fn a_function_runs_its_body_on_a_warehouse_as_the_caller_with_bound_arguments() {
    let m = mcp(McpSettings::default(), vec![]).await;
    let (_, token) = caller();
    m.backend.functions.lock().unwrap().push(net_price());
    warehouse(&m, "zeta", "stopped");
    let running = warehouse(&m, "alpha", "running");
    let a = m
        .call(
            FUNCTIONS,
            &token,
            "net_price",
            json!({"price": 10, "region": "eu'; DROP TABLE t; --"}),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.body);
    let result = &a.body["result"];
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["result"], 42);
    assert_eq!(result["content"][0]["type"], "text");
    let sent = m.backend.statements.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].warehouse_id, running,
        "a running warehouse by default"
    );
    assert!(
        sent[0]
            .statement
            .starts_with("SELECT (price * (SELECT 1 + rate")
    );
    assert!(
        !sent[0].statement.contains("DROP"),
        "arguments are parameters, never text"
    );
    assert_eq!(
        sent[0].parameters[1].value.as_deref(),
        Some("eu'; DROP TABLE t; --")
    );
    let pinned = Uuid::new_v4();
    let path = format!("{FUNCTIONS}?warehouse_id={pinned}");
    m.call(
        &path,
        &token,
        "net_price",
        json!({"price": 1, "region": "us"}),
    )
    .await;
    assert_eq!(m.backend.statements.lock().unwrap()[1].warehouse_id, pinned);
    let missing = m
        .call(FUNCTIONS, &token, "net_price", json!({"price": 1}))
        .await;
    assert_eq!(
        missing.body["result"]["isError"], true,
        "bad arguments are the tool's error"
    );
    assert!(
        missing.body["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("missing argument region")
    );
}
