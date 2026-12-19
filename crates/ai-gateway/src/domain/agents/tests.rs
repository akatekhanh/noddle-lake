use super::*;
use serde_json::json;

fn spec(v: Value) -> AgentSpec {
    serde_json::from_value(v).unwrap()
}

#[test]
fn configured_tools_name_their_server() {
    let s = spec(json!({"chat_endpoint": "chat", "tools": [
        {"type": "uc_function", "ref": "main.sales.revenue"},
        {"type": "vector_search", "ref": "main.docs.idx"},
        {"type": "qa_space", "ref": "0b7f3c2e-8a51-4d2f-9a35-1f2e3d4c5b6a"},
        {"type": "mcp", "ref": "sql"}
    ]}));
    assert_eq!(s.max_steps, 8);
    let servers: Vec<ToolServer> = s.tools.iter().map(|t| t.server().unwrap()).collect();
    assert_eq!(servers[0].path, "functions/main/sales");
    assert_eq!(servers[0].only.as_deref(), Some("revenue"));
    assert_eq!(servers[1].path, "vector-search/main/docs");
    assert_eq!(
        servers[2].path,
        "qa-spaces/0b7f3c2e-8a51-4d2f-9a35-1f2e3d4c5b6a"
    );
    assert_eq!(
        (servers[3].path.as_str(), servers[3].only.as_deref()),
        ("sql", None)
    );
    let bad = AgentTool {
        kind: ToolType::UcFunction,
        reference: "nodots".into(),
        description: None,
    };
    assert!(bad.server().is_err());
}

fn listed(name: &str) -> ListedTool {
    ListedTool {
        name: name.into(),
        description: format!("{name} tool"),
        input_schema: json!({"type": "object"}),
    }
}

#[test]
fn offered_names_are_unique_and_model_safe() {
    let mut names = ToolNames::default();
    let fns = ToolServer {
        path: "functions/main/sales".into(),
        only: Some("revenue".into()),
    };
    names.offer(
        &fns,
        vec![listed("revenue"), listed("other")],
        Some("Revenue by month"),
    );
    let qa = ToolServer {
        path: "qa-spaces/x".into(),
        only: None,
    };
    names.offer(&qa, vec![listed("ask")], None);
    names.offer(&qa, vec![listed("ask")], None);
    names.offer(&qa, vec![listed("a.b c")], None);
    let n: Vec<&str> = names.offered.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(n, vec!["revenue", "ask", "ask_2", "a_b_c"]);
    assert_eq!(names.offered[0].description, "Revenue by month");
    assert_eq!(names.find("ask_2").unwrap().tool, "ask");
    assert_eq!(names.definitions()[0]["function"]["name"], "revenue");
}

#[test]
fn a_turn_reads_content_and_tool_calls() {
    let body = json!({"choices": [{"message": {"role": "assistant", "content": null,
    "tool_calls": [
        {"id": "c1", "type": "function", "function": {"name": "revenue", "arguments": "{\"month\":\"2026-11\"}"}},
        {"id": "c2", "type": "function", "function": {"name": "ask", "arguments": "not json"}}
    ]}}]});
    let t = read_turn(&body).unwrap();
    assert_eq!(t.calls.len(), 2);
    assert_eq!(t.calls[0].arguments.as_ref().unwrap()["month"], "2026-11");
    assert!(t.calls[1].arguments.is_err());
    let plain = read_turn(&json!({"choices": [{"message": {"role": "assistant",
        "content": [{"type": "text", "text": "4"}, {"type": "text", "text": "2"}]}}]}))
    .unwrap();
    assert_eq!((plain.content.as_str(), plain.calls.len()), ("42", 0));
    assert!(read_turn(&json!({"error": "x"})).is_none());
}

#[test]
fn the_conversation_starts_with_the_system_prompt() {
    let s =
        spec(json!({"chat_endpoint": "chat", "system_prompt": "Be brief.", "temperature": 0.2}));
    let mut c = Conversation::start(
        &s,
        &json!({"messages": [
            {"role": "user", "content": "first"},
            {"role": "assistant", "content": "ok"},
            {"role": "user", "content": "total?"}
        ]}),
    )
    .unwrap();
    assert_eq!(c.messages[0]["role"], "system");
    assert_eq!(c.request_text(), "total?");
    let mut tools = ToolNames::default();
    let body = c.body(&s, &tools);
    assert!(body.get("tools").is_none());
    assert_eq!(body["model"], "chat");
    assert_eq!(body["temperature"], json!(0.2));
    tools.offer(
        &ToolServer {
            path: "sql".into(),
            only: None,
        },
        vec![listed("execute_sql")],
        None,
    );
    assert_eq!(c.body(&s, &tools)["tools"][0]["type"], "function");
    c.tool_result("c1", &"z".repeat(MAX_TOOL_OUTPUT + 9));
    assert_eq!(
        c.messages.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .len(),
        MAX_TOOL_OUTPUT
    );
    assert!(Conversation::start(&s, &json!({"messages": []})).is_err());
    assert!(Conversation::start(&s, &json!({"input": "x"})).is_err());
}
