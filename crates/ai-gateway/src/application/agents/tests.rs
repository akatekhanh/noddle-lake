//! The agent loop over in-process fakes: a scripted chat provider, a
//! control plane answering sessions, an authorizer with denials and a tool
//! set with refusals. Nothing leaves the process.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

use super::{AgentDeps, AgentService};
use crate::application::invoke::{InvokeRequest, InvokeService, Invoked, Route};
use crate::application::{Deps, system_clock};
use crate::domain::AiError;
use crate::domain::agents::ListedTool;
use crate::domain::config::ServingConfig;
use crate::domain::rows::Cell;
use crate::ports::agents::{AgentTools, ToolInvocation, ToolOutput};
use crate::ports::{
    Authorizer, AuthzError, ConnectionInfo, ControlPlane, EndpointSession, IndexSession,
    InferenceTarget, LakeRow, LakeRows, PayloadLog, PayloadRecord, Provider, ProviderCall,
    ProviderKeys, ProviderReply, ProviderStream, StoreRef, TraceSession, UsageReport,
};
use lake_query_gateway::application::gate::TokenGate;

const KEY: &[u8] = b"agent-test-data-token-key-agent-test";
const PROMPT: &str = "PROMPT-what-was-revenue";

fn token(principal: Uuid, ws: Uuid) -> String {
    let claims = json!({"sub": principal, "ws": ws, "acc": Uuid::new_v4(), "fga_store": "S",
        "exp": chrono::Utc::now().timestamp() + 600, "typ": "data", "aud": "lake-query-gateway"});
    let body = URL_SAFE_NO_PAD.encode(claims.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(KEY).unwrap();
    mac.update(body.as_bytes());
    format!(
        "{body}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}

#[derive(Default)]
struct World {
    /// Chat answers, in order; the provider records every body it gets.
    replies: Mutex<VecDeque<(u16, Value)>>,
    bodies: Mutex<Vec<Value>>,
    usage: Mutex<Vec<UsageReport>>,
    sessions: Mutex<Vec<String>>,
    denied: Mutex<Vec<(String, String)>>,
    rows: Mutex<Vec<LakeRow>>,
    calls: Mutex<Vec<ToolInvocation>>,
}

struct Fake(Arc<World>);

#[async_trait::async_trait]
impl Provider for Fake {
    async fn call(&self, call: ProviderCall) -> Result<ProviderReply, AiError> {
        self.0.bodies.lock().unwrap().push(call.body);
        let (status, body) = self
            .0
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or((500, json!({})));
        Ok(ProviderReply { status, body })
    }
    async fn stream(&self, _: ProviderCall) -> Result<ProviderStream, AiError> {
        Err(AiError::Unavailable("no streams here".into()))
    }
}

fn agent_config() -> ServingConfig {
    serde_json::from_value(json!({
        "served_entities": [{"name": "v2", "entity_name": "c.s.agent"}],
        "traffic": [{"served_entity": "v2", "percentage": 100}],
    }))
    .unwrap()
}

#[async_trait::async_trait]
impl ControlPlane for Fake {
    async fn endpoint_session(&self, _: &str, name: &str) -> Result<EndpointSession, AiError> {
        self.0.sessions.lock().unwrap().push(name.to_string());
        let (config, connections, inference) = if name == "agent" {
            let mut c = agent_config();
            c.served_entities[0].agent = Some(
                serde_json::from_value(json!({"model": "c.s.agent", "version": 2,
                    "system_prompt": "Answer from the tools.", "chat_endpoint": "chat",
                    "max_steps": 3, "tools": [
                        {"type": "uc_function", "ref": "main.sales.revenue"},
                        {"type": "mcp", "ref": "sql"},
                        {"type": "qa_space", "ref": "0b7f3c2e-8a51-4d2f-9a35-1f2e3d4c5b6a"}]}))
                .unwrap(),
            );
            let target = InferenceTarget {
                payload_table: None,
                traces_table: Some("c.s.agent_traces".into()),
                catalog_token: "creator-token".into(),
            };
            (c, vec![], Some(target))
        } else {
            let c: ServingConfig = serde_json::from_value(json!({"served_entities": [{"name": "a",
                "external_model": {"connection": "openai", "provider_model": "gpt"}}],
                "traffic": [{"served_entity": "a", "percentage": 100}]}))
            .unwrap();
            let conn = ConnectionInfo {
                id: Uuid::nil(),
                name: "openai".into(),
                base_url: Some("http://provider.invalid/v1".into()),
            };
            (c, vec![conn], None)
        };
        Ok(EndpointSession {
            principal: "ann".into(),
            endpoint_id: Uuid::new_v5(&Uuid::nil(), name.as_bytes()),
            name: name.into(),
            config,
            connections,
            groups: vec![],
            inference,
        })
    }
    async fn index_session(&self, _: &str, _: &str) -> Result<IndexSession, AiError> {
        Err(AiError::NotFound("no index".into()))
    }
    async fn report_usage(&self, _: &str, r: &UsageReport) -> Result<(), AiError> {
        self.0.usage.lock().unwrap().push(r.clone());
        Ok(())
    }
    async fn trace_session(&self, _: &str, _: &str) -> Result<TraceSession, AiError> {
        Err(AiError::NotFound("no traces".into()))
    }
}

#[async_trait::async_trait]
impl Authorizer for Fake {
    async fn is_member(&self, _: StoreRef<'_>, _: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(true)
    }
    async fn holds(
        &self,
        _: StoreRef<'_>,
        _: (Uuid, Uuid),
        rel: &str,
        obj: &str,
    ) -> Result<bool, AuthzError> {
        let denied = self.0.denied.lock().unwrap();
        Ok(!denied.iter().any(|(r, o)| r == rel && o == obj))
    }
}

impl ProviderKeys for Fake {
    fn key(&self, _: Uuid) -> Result<Option<String>, AiError> {
        Ok(Some("sk-test".into()))
    }
}

#[async_trait::async_trait]
impl PayloadLog for Fake {
    async fn append(&self, _: &PayloadRecord) -> Result<(), String> {
        Ok(())
    }
}

impl LakeRows for Fake {
    fn push(&self, row: LakeRow) {
        self.0.rows.lock().unwrap().push(row);
    }
}

#[async_trait::async_trait]
impl AgentTools for Fake {
    async fn list(
        &self,
        _: &str,
        server: &str,
        governing: &str,
        _: Option<Uuid>,
    ) -> Result<Vec<ListedTool>, AiError> {
        assert_eq!(governing, "agent");
        let tool = |n: &str| ListedTool {
            name: n.into(),
            description: format!("{n} tool"),
            input_schema: json!({"type": "object"}),
        };
        match server {
            "functions/main/sales" => Ok(vec![tool("revenue"), tool("costs")]),
            "sql" => Ok(vec![tool("execute_sql")]),
            // The caller may not run the space: nothing is listed.
            _ => Err(AiError::PermissionDenied(
                "PERMISSION_DENIED: no CAN_RUN".into(),
            )),
        }
    }
    async fn call(&self, _: &str, call: ToolInvocation) -> Result<ToolOutput, AiError> {
        self.0.calls.lock().unwrap().push(call.clone());
        match call.tool.as_str() {
            "revenue" => Ok(ToolOutput {
                text: "[[42]]".into(),
                is_error: false,
            }),
            _ => Err(AiError::PermissionDenied(
                "PERMISSION_DENIED: you do not have SELECT on table main.sales.orders.".into(),
            )),
        }
    }
}

fn service(world: &Arc<World>) -> Arc<AgentService> {
    let fake = Arc::new(Fake(world.clone()));
    let invoke = Arc::new(InvokeService::new(Deps {
        gate: TokenGate::new(KEY.to_vec()),
        authorizer: fake.clone(),
        control: fake.clone(),
        keys: fake.clone(),
        provider: fake.clone(),
        payloads: fake.clone(),
        rows: fake.clone(),
        clock: system_clock(),
        roll: Arc::new(|| 0),
    }));
    AgentService::new(AgentDeps {
        invoke,
        tools: fake.clone(),
        rows: fake,
        clock: system_clock(),
    })
}

fn tool_call(id: &str, name: &str, args: Value) -> (u16, Value) {
    (
        200,
        json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
        {"id": id, "type": "function", "function": {"name": name, "arguments": args.to_string()}}]}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 2}}),
    )
}

fn answer(text: &str) -> (u16, Value) {
    (
        200,
        json!({"choices": [{"message": {"role": "assistant", "content": text}}],
        "usage": {"prompt_tokens": 20, "completion_tokens": 5}}),
    )
}

async fn ask(world: &Arc<World>, stream: bool) -> Result<Invoked, AiError> {
    let s = service(world);
    let req = InvokeRequest {
        token: token(Uuid::new_v4(), Uuid::new_v4()),
        endpoint: "agent".into(),
        route: Route::Chat,
        body: json!({"model": "agent", "stream": stream,
            "messages": [{"role": "user", "content": PROMPT}]}),
        traceparent: None,
    };
    s.invoke().invoke(req).await
}

fn json_body(r: Result<Invoked, AiError>) -> Value {
    match r.unwrap() {
        Invoked::Json { body, .. } => body,
        Invoked::Stream { .. } => panic!("expected JSON"),
    }
}

fn tool_names(body: &Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .map(|t| {
            t.iter()
                .map(|x| x["function"]["name"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

// covers("AC-AI17-02")
#[tokio::test]
async fn tools_run_as_the_caller_and_refusals_go_back_to_the_model() {
    let world = Arc::new(World::default());
    world.replies.lock().unwrap().extend([
        tool_call("c1", "revenue", json!({"month": "2026-11"})),
        tool_call(
            "c2",
            "execute_sql",
            json!({"statement": "SELECT * FROM main.sales.orders"}),
        ),
        answer("Revenue was 42."),
    ]);
    let body = json_body(ask(&world, false).await);
    assert_eq!(body["choices"][0]["message"]["content"], "Revenue was 42.");
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
    let bodies = world.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 3);
    // Only what the caller may run is offered: the function (not its
    // sibling), SQL, and not the Q&A space the caller may not run.
    assert_eq!(tool_names(&bodies[0]), vec!["revenue", "execute_sql"]);
    assert_eq!(bodies[0]["messages"][0]["role"], "system");
    let calls = world.calls.lock().unwrap().clone();
    assert_eq!(calls[0].server, "functions/main/sales");
    assert_eq!(calls[0].governing, "agent");
    assert!(calls[0].traceparent.is_some());
    // The refused call came back to the model as the tool's error.
    let last = bodies[2]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["role"], "tool");
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .contains("do not have SELECT")
    );
    let steps: Vec<(String, String)> = body["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["type"].as_str().unwrap().into(),
                s["status"].as_str().unwrap().into(),
            )
        })
        .collect();
    let want = [
        ("model", "ok"),
        ("tool", "ok"),
        ("model", "ok"),
        ("tool", "error"),
        ("model", "ok"),
    ];
    assert_eq!(steps.len(), want.len());
    for (got, (t, s)) in steps.iter().zip(want) {
        assert_eq!((got.0.as_str(), got.1.as_str()), (t, s));
    }
    // Usage of the run: the agent call counts every turn's tokens.
    assert_eq!(body["usage"]["prompt_tokens"], 40);
}

// covers("AC-AI17-02")
#[tokio::test]
async fn a_run_stops_after_max_steps_and_a_denied_chat_endpoint_refuses_it() {
    let world = Arc::new(World::default());
    world
        .replies
        .lock()
        .unwrap()
        .extend((0..5).map(|i| tool_call(&format!("c{i}"), "revenue", json!({}))));
    let body = json_body(ask(&world, false).await);
    assert_eq!(body["choices"][0]["finish_reason"], "max_steps");
    assert_eq!(world.bodies.lock().unwrap().len(), 3);
    assert_eq!(world.calls.lock().unwrap().len(), 2);

    let world = Arc::new(World::default());
    let chat = format!("serving_endpoint:{}", Uuid::new_v5(&Uuid::nil(), b"chat"));
    world
        .denied
        .lock()
        .unwrap()
        .push(("can_query".into(), chat));
    let err = ask(&world, false).await.err().unwrap();
    assert!(
        matches!(&err, AiError::PermissionDenied(m) if m.contains("CAN_QUERY")),
        "{err:?}"
    );
    assert!(world.bodies.lock().unwrap().is_empty());
}

fn text(row: &LakeRow, column: &str) -> Option<String> {
    row.cells
        .iter()
        .find(|(c, _)| *c == column)
        .and_then(|(_, cell)| match cell {
            Cell::Text(t) => t.clone(),
            _ => None,
        })
}

// covers("AC-AI17-03")
#[tokio::test]
async fn a_run_is_one_trace_with_a_span_per_turn_and_tool() {
    let world = Arc::new(World::default());
    world
        .replies
        .lock()
        .unwrap()
        .extend([tool_call("c1", "revenue", json!({})), answer("42")]);
    let r = ask(&world, false).await.unwrap();
    let Invoked::Json { meta, .. } = r else {
        panic!("json")
    };
    let rows = world.rows.lock().unwrap().clone();
    let spans: Vec<&LakeRow> = rows
        .iter()
        .filter(|r| r.table == "c.s.agent_traces")
        .collect();
    let names: Vec<String> = spans.iter().map(|r| text(r, "name").unwrap()).collect();
    assert!(
        names.contains(&"invoke_agent agent".to_string()),
        "{names:?}"
    );
    for n in ["chat chat", "execute_tool revenue", "respond agent"] {
        assert_eq!(
            names.iter().filter(|x| *x == n).count(),
            if n == "chat chat" { 2 } else { 1 },
            "{n}"
        );
    }
    let root = spans
        .iter()
        .find(|r| text(r, "name").unwrap() == "invoke_agent agent")
        .unwrap();
    let root_id = text(root, "span_id").unwrap();
    for s in &spans {
        assert_eq!(text(s, "trace_id").unwrap(), meta.trace_id);
        if text(s, "name").unwrap() != "invoke_agent agent" {
            assert_eq!(text(s, "parent_span_id").unwrap(), root_id);
        }
        assert_eq!(s.token, "creator-token");
    }
    let respond = spans
        .iter()
        .find(|r| text(r, "name").unwrap() == "respond agent")
        .unwrap();
    assert!(text(respond, "attributes").unwrap().contains(PROMPT));
    // The model turns ran on the chat endpoint, admitted as the caller.
    assert_eq!(
        world
            .sessions
            .lock()
            .unwrap()
            .iter()
            .filter(|s| *s == "chat")
            .count(),
        2
    );
}

// covers("AC-AI17-07")
#[tokio::test]
async fn the_control_plane_gets_names_and_counts_only() {
    let world = Arc::new(World::default());
    world.replies.lock().unwrap().extend([
        tool_call("c1", "revenue", json!({"month": "x"})),
        answer("ANSWER-42"),
    ]);
    json_body(ask(&world, false).await);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let usage = world.usage.lock().unwrap().clone();
    assert!(
        usage
            .iter()
            .any(|u| u.endpoint == "agent" && u.served_entity.as_deref() == Some("v2"))
    );
    let seen = format!("{usage:?}{:?}", world.sessions.lock().unwrap());
    for secret in [PROMPT, "ANSWER-42", "[[42]]", "month"] {
        assert!(!seen.contains(secret), "{secret} reached the control plane");
    }
}

#[tokio::test]
async fn a_streamed_run_sends_steps_then_the_completion() {
    let world = Arc::new(World::default());
    world
        .replies
        .lock()
        .unwrap()
        .extend([tool_call("c1", "revenue", json!({})), answer("42")]);
    let Invoked::Stream { mut chunks, .. } = ask(&world, true).await.unwrap() else {
        panic!("stream")
    };
    let mut all = String::new();
    while let Some(c) = chunks.recv().await {
        all.push_str(&String::from_utf8(c.unwrap()).unwrap());
    }
    assert_eq!(all.matches("event: step").count(), 3);
    assert!(all.contains("event: completion"));
    assert!(all.ends_with("data: [DONE]\n\n"));
}
