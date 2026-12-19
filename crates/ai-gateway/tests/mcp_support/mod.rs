//! Test doubles of the MCP servers (phase 16): an in-memory control plane
//! (endpoint and index sessions, usage), authorizer, DuckDB engine, rows
//! writer and MCP backend (catalog listings, statements, Q&A answers,
//! token exchange), and the MCP router over them on 127.0.0.1:0. Nothing
//! here calls a provider, the metastore or a query gateway.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

use lake_ai_gateway::adapters::http_mcp::mcp_router;
use lake_ai_gateway::adapters::keys::StoreKeys;
use lake_ai_gateway::adapters::payload::PayloadFiles;
use lake_ai_gateway::adapters::provider::HttpProvider;
use lake_ai_gateway::application::invoke::InvokeService;
use lake_ai_gateway::application::mcp::{McpDeps, McpService, McpSettings};
use lake_ai_gateway::application::vector::{VectorDeps, VectorService};
use lake_ai_gateway::application::{Deps, system_clock};
use lake_ai_gateway::domain::AiError;
use lake_ai_gateway::domain::config::ServingConfig;
use lake_ai_gateway::domain::mcp::protocol::MODERN;
use lake_ai_gateway::domain::rows::Cell;
use lake_ai_gateway::ports::{
    Authorizer, AuthzError, Cancel, ControlPlane, EndpointSession, EngineRun, IndexSession,
    InferenceTarget, LakeRow, LakeRows, StoreRef, TraceSession, UsageReport, WarehouseEngine,
};
use lake_query_gateway::adapters::cors::CorsPolicy;
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::domain::statements::Rows;
use lake_query_gateway::ports::warehouse::{EngineFailure, EngineOutput};

mod backend;
pub use backend::Backend;

pub const DATA_KEY: &[u8] = b"test-data-token-key-test-data-token-key";
pub const ORIGIN: &str = "http://localhost:3470";

/// A data token for `principal` in workspace `ws`.
pub fn data_token(principal: Uuid, ws: Uuid) -> String {
    let claims = json!({
        "sub": principal, "ws": ws, "acc": Uuid::from_u128(77), "fga_store": "01STORE",
        "exp": chrono::Utc::now().timestamp() + 600, "typ": "data", "aud": "lake-query-gateway"
    });
    let body = URL_SAFE_NO_PAD.encode(claims.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(DATA_KEY).unwrap();
    mac.update(body.as_bytes());
    format!(
        "{body}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}

/// OpenFGA as a set of (principal, relation, object).
#[derive(Default)]
pub struct Fga(pub Mutex<BTreeSet<(Uuid, String, String)>>);

#[async_trait::async_trait]
impl Authorizer for Fga {
    async fn is_member(&self, _: StoreRef<'_>, _: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(true)
    }
    async fn holds(
        &self,
        _: StoreRef<'_>,
        caller: (Uuid, Uuid),
        relation: &str,
        object: &str,
    ) -> Result<bool, AuthzError> {
        let key = (caller.0, relation.to_string(), object.to_string());
        Ok(self.0.lock().unwrap().contains(&key))
    }
}

/// The control plane's AI channel: sessions by name, usage kept.
#[derive(Default)]
pub struct Control {
    pub endpoints: Mutex<BTreeMap<String, EndpointSession>>,
    pub index: Mutex<Option<IndexSession>>,
    pub usage: Mutex<Vec<UsageReport>>,
}

fn not_found() -> AiError {
    AiError::NotFound("NOT_FOUND: no such object".into())
}

#[async_trait::async_trait]
impl ControlPlane for Control {
    async fn endpoint_session(&self, _: &str, name: &str) -> Result<EndpointSession, AiError> {
        self.endpoints
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .ok_or_else(not_found)
    }
    async fn index_session(&self, _: &str, name: &str) -> Result<IndexSession, AiError> {
        let found = self.index.lock().unwrap().clone();
        found.filter(|i| i.table == name).ok_or_else(not_found)
    }
    async fn report_usage(&self, _: &str, report: &UsageReport) -> Result<(), AiError> {
        self.usage.lock().unwrap().push(report.clone());
        Ok(())
    }
    async fn trace_session(&self, _: &str, _: &str) -> Result<TraceSession, AiError> {
        Err(not_found())
    }
}

/// DuckDB stand-in: every index read answers these rows.
pub struct IndexEngine(pub Vec<Vec<Value>>);

#[async_trait::async_trait]
impl WarehouseEngine for IndexEngine {
    async fn run(&self, _: EngineRun, _: Cancel) -> Result<EngineOutput, EngineFailure> {
        Ok(EngineOutput {
            rows: Rows {
                columns: vec![],
                rows: self.0.clone(),
                truncated: false,
            },
            profile: None,
        })
    }
}

#[derive(Default)]
pub struct KeptRows(pub Mutex<Vec<LakeRow>>);

impl LakeRows for KeptRows {
    fn push(&self, row: LakeRow) {
        self.0.lock().unwrap().push(row);
    }
}

/// Everything one test needs.
pub struct Mcp {
    pub url: String,
    pub fga: Arc<Fga>,
    pub control: Arc<Control>,
    pub backend: Arc<Backend>,
    pub rows: Arc<KeptRows>,
    pub http: reqwest::Client,
}

/// The MCP router over the doubles; the index reads answer `index_rows`.
pub async fn mcp(settings: McpSettings, index_rows: Vec<Vec<Value>>) -> Mcp {
    let gate = TokenGate::new(DATA_KEY.to_vec());
    let fga = Arc::new(Fga::default());
    let control = Arc::new(Control::default());
    let backend = Arc::new(Backend::default());
    let rows = Arc::new(KeptRows::default());
    let http = reqwest::Client::new();
    let dir = std::env::temp_dir().join(format!("ai-gateway-mcp-{}", Uuid::new_v4()));
    let invoke = Arc::new(InvokeService::new(Deps {
        gate: gate.clone(),
        authorizer: fga.clone(),
        control: control.clone(),
        keys: Arc::new(StoreKeys::new(None)),
        provider: Arc::new(HttpProvider::new(http.clone())),
        payloads: Arc::new(PayloadFiles::new(dir)),
        rows: rows.clone(),
        clock: system_clock(),
        roll: Arc::new(|| 0),
    }));
    let vector = Arc::new(VectorService::new(VectorDeps {
        gate: gate.clone(),
        authorizer: fga.clone(),
        control: control.clone(),
        engine: Arc::new(IndexEngine(index_rows)),
        invoke,
        clock: system_clock(),
    }));
    let service = Arc::new(McpService::new(McpDeps {
        gate,
        authorizer: fga.clone(),
        control: control.clone(),
        backend: backend.clone(),
        vector,
        rows: rows.clone(),
        clock: system_clock(),
        settings,
    }));
    let cors = Arc::new(CorsPolicy::parse(ORIGIN).unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = mcp_router(service, cors);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Mcp {
        url: format!("http://{addr}/api/1.0/ai/mcp"),
        fga,
        control,
        backend,
        rows,
        http,
    }
}

/// One answer: status, headers and JSON body (Null when empty).
pub struct Answer {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub body: Value,
}

impl Mcp {
    pub fn allow(&self, principal: Uuid, relation: &str, object: String) {
        self.fga
            .0
            .lock()
            .unwrap()
            .insert((principal, relation.to_string(), object));
    }

    /// A governing endpoint `name` with `config` extras and its inference tables.
    pub fn endpoint(&self, name: &str, extra: Value, inference: bool) -> Uuid {
        let id = Uuid::new_v4();
        let mut config = json!({ "served_entities": [{ "name": "primary" }] });
        for (k, v) in extra.as_object().unwrap() {
            config[k] = v.clone();
        }
        let config: ServingConfig = serde_json::from_value(config).unwrap();
        let session = EndpointSession {
            principal: "ann@example.test".into(),
            endpoint_id: id,
            name: name.into(),
            config,
            connections: vec![],
            groups: vec![],
            inference: inference.then(|| InferenceTarget {
                payload_table: Some("main.ops.gov_payload".into()),
                traces_table: Some("main.ops.gov_traces".into()),
                catalog_token: "job:writer".into(),
            }),
        };
        self.control
            .endpoints
            .lock()
            .unwrap()
            .insert(name.into(), session);
        id
    }

    /// POST `body` to `<url><path>` with `token` and extra headers.
    pub async fn post(
        &self,
        path: &str,
        token: Option<&str>,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Answer {
        let mut req = self
            .http
            .post(format!("{}{path}", self.url))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string());
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let response = req.send().await.unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let text = response.text().await.unwrap();
        let body = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap()
        };
        Answer {
            status,
            headers,
            body,
        }
    }

    /// A handshake-era JSON-RPC request (no MCP headers, no _meta).
    pub async fn rpc(&self, path: &str, token: &str, method: &str, params: Value) -> Answer {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        self.post(path, Some(token), &[], &body.to_string()).await
    }

    /// tools/call of `name` with `args` (handshake era).
    pub async fn call(&self, path: &str, token: &str, name: &str, args: Value) -> Answer {
        self.rpc(
            path,
            token,
            "tools/call",
            json!({ "name": name, "arguments": args }),
        )
        .await
    }

    /// The names tools/list answers.
    pub async fn tool_names(&self, path: &str, token: &str) -> Vec<String> {
        let a = self.rpc(path, token, "tools/list", json!({})).await;
        assert_eq!(a.status, 200, "{}", a.body);
        a.body["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }
}

/// A catalog function as listFunctions answers it.
pub fn function(name: &str, browse_only: bool, params: Value, definition: &str) -> Value {
    json!({
        "name": name, "full_name": format!("main.sales.{name}"), "catalog_name": "main",
        "schema_name": "sales", "comment": format!("{name} of an order"), "input_params": params,
        "data_type": "DOUBLE", "routine_body": "SQL", "routine_definition": definition,
        "browse_only": browse_only
    })
}

// Shared by the MCP test files ---------------------------------------------

pub const FUNCTIONS: &str = "/functions/main/sales";
pub const VECTORS: &str = "/vector-search/main/docs";
pub const SQL: &str = "/sql";

pub fn modern(method: &str, params: Value) -> String {
    let mut params = params;
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "test-client", "version": "1"}
    });
    json!({"jsonrpc": "2.0", "id": "m1", "method": method, "params": params}).to_string()
}

pub fn caller() -> (Uuid, String) {
    let principal = Uuid::new_v4();
    (principal, data_token(principal, Uuid::new_v4()))
}

pub fn warehouse(m: &Mcp, name: &str, state: &str) -> Uuid {
    let id = Uuid::new_v4();
    m.backend
        .warehouses
        .lock()
        .unwrap()
        .push(json!({"id": id.to_string(), "name": name, "kind": "sql_warehouse", "state": state}));
    id
}

pub fn net_price() -> Value {
    function(
        "net_price",
        false,
        json!([{"name": "price", "type_text": "DOUBLE"}, {"name": "region", "type_text": "STRING"}]),
        "price * (SELECT 1 + rate FROM main.sales.tax WHERE r = region)",
    )
}

pub fn denied(a: &Answer) -> (Value, Value) {
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.body["error"]["code"], -31003, "{}", a.body);
    assert_eq!(a.body["error"]["data"]["error_code"], "PERMISSION_DENIED");
    (
        a.body["error"]["data"]["privilege"].clone(),
        a.body["error"]["message"].clone(),
    )
}

pub fn index_session() -> IndexSession {
    IndexSession {
        principal: "ann@example.test".into(),
        index_id: Uuid::new_v4(),
        table_id: Uuid::from_u128(11),
        table: "main.docs.chunks_idx".into(),
        catalog: "main".into(),
        primary_key: "id".into(),
        text_column: None,
        embedding_endpoint: None,
        embedding_dimension: Some(3),
        catalog_token: "job:catalog-token".into(),
    }
}

pub fn payload_cell(row: &lake_ai_gateway::ports::LakeRow, column: &str) -> Option<String> {
    row.cells
        .iter()
        .find(|(c, _)| *c == column)
        .and_then(|(_, cell)| match cell {
            Cell::Text(t) => t.clone(),
            _ => None,
        })
}
