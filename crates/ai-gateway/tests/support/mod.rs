//! Test doubles started in-process: a fake OpenAI-compatible provider and
//! a fake control plane (both axum on 127.0.0.1:0, recording every request
//! they get), an in-memory authorizer, a fake DuckDB engine, and the
//! gateway itself wired to them. Nothing here calls a real provider.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

use lake_ai_gateway::adapters::control::AiChannel;
use lake_ai_gateway::adapters::http::{Services, router};
use lake_ai_gateway::adapters::keys::{API_KEY, StoreKeys};
use lake_ai_gateway::adapters::payload::PayloadFiles;
use lake_ai_gateway::adapters::provider::HttpProvider;
use lake_ai_gateway::application::invoke::InvokeService;
use lake_ai_gateway::application::vector::{VectorDeps, VectorService};
use lake_ai_gateway::application::{Deps, system_clock};
use lake_ai_gateway::ports::{
    Authorizer, AuthzError, Cancel, EngineRun, StoreRef, WarehouseEngine,
};
use lake_query_gateway::adapters::cors::CorsPolicy;
use lake_query_gateway::adapters::secret_files::{SecretFiles, SecretKey};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::domain::secrets::{KeyOwner, Namespace, Stamp};
use lake_query_gateway::domain::statements::Rows;
use lake_query_gateway::ports::warehouse::{EngineFailure, EngineOutput};

pub const DATA_KEY: &[u8] = b"test-data-token-key-test-data-token-key";
/// The BYOK provider key; it must never come back or reach the control plane.
pub const SECRET: &str = "sk-byok-NEVER-ECHO-7f3a9c";
pub const PROMPT: &str = "PROMPT-TEXT-what-is-the-plan";
pub const COMPLETION: &str = "COMPLETION-TEXT-the-plan-is-ready";

pub type Log = Arc<Mutex<Vec<String>>>;

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// A provider that echoes the key it got (a misbehaving one): the gateway
/// must redact it everywhere.
async fn provider_chat(
    State(log): State<Log>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let auth = headers["authorization"].to_str().unwrap().to_string();
    log.lock().unwrap().push(format!("{auth} {body}"));
    let echo = format!(
        "{COMPLETION} (debug {auth}) user said: {}",
        body["messages"][0]["content"]
    );
    if body["stream"] == json!(true) {
        let half = SECRET.len() / 2;
        let sse = format!(
            "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            json!({"choices": [{"delta": {"content": format!("{COMPLETION} {}", &SECRET[..half])}}]}),
            json!({"choices": [{"delta": {"content": &SECRET[half..]}}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 5, "completion_tokens": 9}})
        );
        return ([("content-type", "text/event-stream")], sse).into_response();
    }
    Json(json!({
        "model": body["model"],
        "choices": [{"message": {"role": "assistant", "content": echo}}],
        "usage": {"prompt_tokens": 11, "completion_tokens": 7}
    }))
    .into_response()
}

async fn provider_embeddings(
    State(log): State<Log>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let auth = headers["authorization"].to_str().unwrap().to_string();
    log.lock().unwrap().push(format!("{auth} {body}"));
    Json(
        json!({"data": [{"embedding": [1.0, 0.0, 0.0]}], "model": body["model"],
        "usage": {"prompt_tokens": 3, "completion_tokens": 0}}),
    )
    .into_response()
}

/// The fake provider's base URL (`…/v1`) and its request log.
pub async fn provider() -> (String, Log) {
    let log = Log::default();
    let app = Router::new()
        .route("/v1/chat/completions", post(provider_chat))
        .route("/v1/embeddings", post(provider_embeddings))
        .with_state(log.clone());
    (format!("{}/v1", serve(app).await), log)
}

/// What the fake control plane answers.
pub struct Plane {
    pub endpoints: BTreeMap<String, Value>,
    pub index: Option<Value>,
    pub log: Log,
}

type Shared = Arc<Mutex<Plane>>;

fn record(p: &Shared, path: &str, headers: &HeaderMap, body: &Value) {
    let auth = headers
        .get("authorization")
        .map(|v| v.to_str().unwrap().to_string());
    let service = headers.contains_key("x-lake-gateway-token");
    let line = format!("{path} service={service} auth={auth:?} {body}");
    p.lock().unwrap().log.lock().unwrap().push(line);
}

async fn endpoint_session(
    State(p): State<Shared>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    record(&p, "endpoint-session", &headers, &b);
    let name = b["name"].as_str().unwrap().to_string();
    // Each data token names its own principal, as the metastore resolves it.
    let token = headers["authorization"].to_str().unwrap().to_string();
    let principal = format!("user-{}", &token[token.len() - 12..]);
    match p.lock().unwrap().endpoints.get(&name) {
        Some(e) => {
            let mut e = e.clone();
            e["principal"] = json!(principal);
            Json(e).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error_code": "NOT_FOUND", "message": "no such endpoint"})),
        )
            .into_response(),
    }
}

async fn index_session(
    State(p): State<Shared>,
    headers: HeaderMap,
    Json(b): Json<Value>,
) -> Response {
    record(&p, "index-session", &headers, &b);
    match p.lock().unwrap().index.clone() {
        Some(i) => Json(i).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn usage(State(p): State<Shared>, headers: HeaderMap, Json(b): Json<Value>) -> StatusCode {
    record(&p, "usage", &headers, &b);
    StatusCode::NO_CONTENT
}

/// The fake control plane's base URL.
pub async fn control_plane(plane: Shared) -> String {
    let app = Router::new()
        .route("/internal/ai/v1/endpoint-session", post(endpoint_session))
        .route("/internal/ai/v1/index-session", post(index_session))
        .route("/internal/ai/v1/usage", post(usage))
        .with_state(plane);
    serve(app).await
}

/// OpenFGA as a set of (principal, relation, object).
#[derive(Default)]
pub struct FakeFga(pub Mutex<BTreeSet<(Uuid, String, String)>>);

#[async_trait::async_trait]
impl Authorizer for FakeFga {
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

/// DuckDB stand-in: answers every statement with fixed rows.
pub struct FakeEngine {
    pub rows: Vec<Vec<Value>>,
    pub sql: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl WarehouseEngine for FakeEngine {
    async fn run(&self, run: EngineRun, _: Cancel) -> Result<EngineOutput, EngineFailure> {
        self.sql.lock().unwrap().push(run.sql.clone());
        Ok(EngineOutput {
            rows: Rows {
                columns: vec![],
                rows: self.rows.clone(),
                truncated: false,
            },
            profile: None,
        })
    }
}

/// A data token for `principal` in workspace `ws` (account claims set).
pub fn data_token(principal: Uuid, ws: Uuid) -> String {
    let claims = json!({
        "sub": principal, "ws": ws, "acc": Uuid::new_v4(), "fga_store": "01STORE",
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

/// Everything one test needs.
pub struct Harness {
    pub gateway: String,
    pub plane: Shared,
    pub plane_log: Log,
    pub provider_log: Log,
    pub provider_url: String,
    pub fga: Arc<FakeFga>,
    pub engine: Arc<FakeEngine>,
    pub connection: Uuid,
    pub payload_dir: std::path::PathBuf,
    pub http: reqwest::Client,
}

/// The data plane's secret store under `dir`, where `connection`'s
/// `api_key` option holds SECRET (as putConnectionSecrets stores it).
fn provider_keys(dir: &std::path::Path, connection: Uuid) -> StoreKeys {
    let store_key = SecretKey::parse(&"ab".repeat(32)).unwrap();
    let store = SecretFiles::new(dir.join("secrets"), &store_key);
    store
        .write_now(
            &Namespace::Connection(connection),
            API_KEY,
            SECRET,
            Stamp {
                owner: KeyOwner::Account(Uuid::new_v4()),
                updated_at: 1,
            },
        )
        .unwrap();
    StoreKeys::new(Some(store))
}

/// The gateway wired to the fakes; the connection `openai` holds SECRET.
pub async fn harness(index_rows: Vec<Vec<Value>>) -> Harness {
    let (provider_url, provider_log) = provider().await;
    let plane_log = Log::default();
    let plane = Arc::new(Mutex::new(Plane {
        endpoints: BTreeMap::new(),
        index: None,
        log: plane_log.clone(),
    }));
    let control_url = control_plane(plane.clone()).await;
    let dir = std::env::temp_dir().join(format!("ai-gateway-test-{}", Uuid::new_v4()));
    let connection = Uuid::new_v4();
    let keys = provider_keys(&dir, connection);
    let fga = Arc::new(FakeFga::default());
    let engine = Arc::new(FakeEngine {
        rows: index_rows,
        sql: Mutex::new(vec![]),
    });
    let http = reqwest::Client::new();
    let gate = TokenGate::new(DATA_KEY.to_vec());
    let control = Arc::new(AiChannel::new(
        http.clone(),
        &control_url,
        DATA_KEY.to_vec(),
    ));
    let invoke = Arc::new(InvokeService::new(Deps {
        gate: gate.clone(),
        authorizer: fga.clone(),
        control: control.clone(),
        keys: Arc::new(keys),
        provider: Arc::new(HttpProvider::new(http.clone())),
        payloads: Arc::new(PayloadFiles::new(dir.join("payloads"))),
        clock: system_clock(),
        roll: Arc::new(|| 42),
    }));
    let vector = Arc::new(VectorService::new(VectorDeps {
        gate,
        authorizer: fga.clone(),
        control,
        engine: engine.clone(),
        invoke: invoke.clone(),
        clock: system_clock(),
    }));
    let app = router(
        Services { invoke, vector },
        Arc::new(CorsPolicy::parse("").unwrap()),
    );
    Harness {
        gateway: serve(app).await,
        plane,
        plane_log,
        provider_log,
        provider_url,
        fga,
        engine,
        connection,
        payload_dir: dir.join("payloads"),
        http,
    }
}

impl Harness {
    /// Register endpoint `name` (task `task`) with `extra` config fields.
    pub fn endpoint(&self, name: &str, task: &str, extra: Value) -> Uuid {
        let id = Uuid::new_v4();
        let mut config = json!({
            "served_entities": [{"name": "primary", "entity_name": "openai",
                "external_model": {"provider_model": "gpt-test", "task": task}}],
            "traffic": [{"served_entity": "primary", "percentage": 100}],
        });
        for (k, v) in extra.as_object().unwrap() {
            config[k] = v.clone();
        }
        let session = json!({
            "principal": "ann@example.test", "endpoint_id": id, "name": name, "config": config,
            "connections": [{"id": self.connection, "name": "openai", "base_url": self.provider_url}]
        });
        self.plane
            .lock()
            .unwrap()
            .endpoints
            .insert(name.into(), session);
        id
    }

    /// Answer index-session with index main.docs.idx on table `table`.
    pub fn index(&self, table: Uuid, endpoint: Option<&str>) {
        self.plane.lock().unwrap().index = Some(json!({
            "principal": "ann@example.test", "index_id": Uuid::new_v4(), "table_id": table,
            "table": "main.docs.idx", "catalog": "main", "primary_key": "id",
            "text_column": endpoint.map(|_| "body"), "embedding_endpoint": endpoint,
            "embedding_dimension": if endpoint.is_some() { Value::Null } else { json!(3) },
            "catalog_token": "job:catalog-token"
        }));
    }

    pub fn allow(&self, principal: Uuid, relation: &str, object: String) {
        self.fga
            .0
            .lock()
            .unwrap()
            .insert((principal, relation.into(), object));
    }

    pub async fn post(&self, path: &str, token: &str, body: Value) -> (u16, String) {
        let r = self
            .http
            .post(format!("{}/api/1.0/ai/{path}", self.gateway))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }

    /// Every body the control plane received, once the usage reports land.
    pub async fn plane_seen(&self) -> String {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        self.plane_log.lock().unwrap().join("\n")
    }
}
