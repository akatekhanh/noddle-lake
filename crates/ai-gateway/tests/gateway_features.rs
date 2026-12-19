//! Feature serving endpoints through the invoke service (phase 17, P17c):
//! a fake control plane (endpoint-session, feature-session, usage over
//! HTTP, so the real AI channel adapter is used), a fake online store and
//! the real in-memory DuckDB for on-demand functions.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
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
use lake_ai_gateway::adapters::features::DuckDbOnDemand;
use lake_ai_gateway::adapters::keys::StoreKeys;
use lake_ai_gateway::adapters::payload::PayloadFiles;
use lake_ai_gateway::adapters::provider::HttpProvider;
use lake_ai_gateway::application::invoke::{InvokeRequest, InvokeService, Invoked, Route};
use lake_ai_gateway::application::{Deps, system_clock};
use lake_ai_gateway::domain::AiError;
use lake_ai_gateway::domain::features::Record;
use lake_ai_gateway::ports::features::{FeatureBackends, OnlineRead, OnlineStore};
use lake_ai_gateway::ports::{Authorizer, AuthzError, LakeRow, LakeRows, StoreRef};
use lake_query_gateway::application::gate::TokenGate;

const DATA_KEY: &[u8] = b"test-data-token-key-test-data-token-key";

/// OpenFGA as a set of (principal, relation, object).
#[derive(Default)]
struct FakeFga(Mutex<BTreeSet<(Uuid, String, String)>>);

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

/// LakeRows that drop every row (no inference table here).
struct NoRows;

impl LakeRows for NoRows {
    fn push(&self, _: LakeRow) {}
}

/// A data token for `principal` in workspace `ws`.
fn data_token(principal: Uuid, ws: Uuid) -> String {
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

/// A key and feature values that must never reach the control plane.
const KEY: &str = "CUST-KEY-7f31";
const SPEND: f64 = 1234.5;

#[derive(Default)]
struct Plane {
    endpoint: Value,
    /// feature-session's answer; None: 403.
    features: Option<Value>,
    log: Vec<String>,
}

type Shared = Arc<Mutex<Plane>>;

async fn endpoint_session(State(p): State<Shared>, Json(b): Json<Value>) -> Response {
    let mut p = p.lock().unwrap();
    p.log.push(format!("endpoint-session {b}"));
    Json(p.endpoint.clone()).into_response()
}

async fn feature_session(State(p): State<Shared>, Json(b): Json<Value>) -> Response {
    let mut p = p.lock().unwrap();
    p.log.push(format!("feature-session {b}"));
    match p.features.clone() {
        Some(f) => Json(f).into_response(),
        None => (
            StatusCode::FORBIDDEN,
            Json(json!({"error_code": "PERMISSION_DENIED",
                "message": "PERMISSION_DENIED: the endpoint's creator ann does not have SELECT on table c.s.customers."})),
        )
            .into_response(),
    }
}

async fn usage(State(p): State<Shared>, Json(b): Json<Value>) -> Response {
    p.lock().unwrap().log.push(format!("usage {b}"));
    StatusCode::NO_CONTENT.into_response()
}

async fn control_plane(plane: Shared) -> String {
    let app = Router::new()
        .route("/internal/ai/v1/endpoint-session", post(endpoint_session))
        .route("/internal/ai/v1/feature-session", post(feature_session))
        .route("/internal/ai/v1/usage", post(usage))
        .with_state(plane);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// Customers 7 (by text) in online.s__customers; records every read.
/// One read: database, table and the keys asked for.
type Read = (String, String, Vec<Vec<String>>);

#[derive(Default)]
struct FakeStore {
    reads: Mutex<Vec<Read>>,
}

#[async_trait::async_trait]
impl OnlineStore for FakeStore {
    async fn lookup(&self, read: OnlineRead<'_>) -> Result<Vec<(Vec<String>, Record)>, AiError> {
        self.reads.lock().unwrap().push((
            read.database.to_string(),
            read.table.to_string(),
            read.keys.to_vec(),
        ));
        let row = json!({"id": KEY, "spend": SPEND, "visits": 5, "secret_col": "x"});
        Ok(read
            .keys
            .iter()
            .filter(|k| k[0] == KEY)
            .map(|k| (k.clone(), row.as_object().unwrap().clone()))
            .collect())
    }
}

struct Fixture {
    invoke: InvokeService,
    plane: Shared,
    store: Arc<FakeStore>,
    fga: Arc<FakeFga>,
    endpoint_id: Uuid,
    caller: Uuid,
    token: String,
}

fn session(endpoint_id: Uuid) -> Value {
    json!({
        "principal": "carol", "endpoint_id": endpoint_id, "name": "churn-features",
        "config": {"served_entities": [{"name": "features", "entity_name": "c.s.churn",
            "entity_type": "feature_spec"}],
            "traffic": [{"served_entity": "features", "percentage": 100}]},
        "connections": [], "agents": []
    })
}

fn features(endpoint_id: Uuid) -> Value {
    json!({
        "principal": "carol", "endpoint_id": endpoint_id, "served_entity": "features",
        "spec": "c.s.churn",
        "lookups": [{"table": "c.s.customers", "database": "db_1", "pg_table": "online.s__customers",
            "primary_keys": ["id"], "lookup_key": ["customer_id"], "features": ["spend", "visits"],
            "rename": {"spend": "spend_30d"}, "synced_snapshot_id": 9, "synced_at": 1}],
        "functions": [{"function": "c.s.per_visit", "data_type": "DOUBLE",
            "definition": "CASE WHEN b = 0 THEN NULL ELSE a / b END",
            "params": [{"name": "a", "type_text": "DOUBLE"}, {"name": "b", "type_text": "BIGINT"}],
            "bindings": {"a": "spend_30d", "b": "visits"}, "output_name": "spend_per_visit"}]
    })
}

async fn fixture(with_backends: bool) -> Fixture {
    let endpoint_id = Uuid::new_v4();
    let plane: Shared = Arc::new(Mutex::new(Plane {
        endpoint: session(endpoint_id),
        features: Some(features(endpoint_id)),
        log: vec![],
    }));
    let url = control_plane(plane.clone()).await;
    let http = reqwest::Client::new();
    let channel = Arc::new(AiChannel::new(http.clone(), &url, DATA_KEY.to_vec()));
    let fga = Arc::new(FakeFga::default());
    let dir = std::env::temp_dir().join(format!("ai-gateway-features-{}", Uuid::new_v4()));
    let invoke = InvokeService::new(Deps {
        gate: TokenGate::new(DATA_KEY.to_vec()),
        authorizer: fga.clone(),
        control: channel.clone(),
        keys: Arc::new(StoreKeys::new(None)),
        provider: Arc::new(HttpProvider::new(http)),
        payloads: Arc::new(PayloadFiles::new(dir)),
        rows: Arc::new(NoRows),
        clock: system_clock(),
        roll: Arc::new(|| 0),
    });
    let store = Arc::new(FakeStore::default());
    if with_backends {
        invoke.set_feature_backends(FeatureBackends {
            control: channel,
            store: store.clone(),
            on_demand: Arc::new(DuckDbOnDemand),
        });
    }
    let caller = Uuid::new_v4();
    let token = data_token(caller, Uuid::new_v4());
    Fixture {
        invoke,
        plane,
        store,
        fga,
        endpoint_id,
        caller,
        token,
    }
}

impl Fixture {
    fn allow_query(&self) {
        let object = format!("serving_endpoint:{}", self.endpoint_id);
        self.fga
            .0
            .lock()
            .unwrap()
            .insert((self.caller, "can_query".into(), object));
    }

    async fn call(&self, body: Value) -> Result<(u16, Value, Option<String>), AiError> {
        let req = InvokeRequest {
            token: self.token.clone(),
            endpoint: "churn-features".into(),
            route: Route::Invocations,
            body,
            traceparent: None,
        };
        match self.invoke.invoke(req).await? {
            Invoked::Json { status, body, meta } => Ok((status, body, meta.served_entity)),
            Invoked::Stream { .. } => panic!("a feature call is never streamed"),
        }
    }

    async fn plane_log(&self) -> String {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        self.plane.lock().unwrap().log.join("\n")
    }
}

// covers("AC-AI17-44")
#[tokio::test]
async fn records_get_looked_up_and_on_demand_features_in_order() {
    let f = fixture(true).await;
    f.allow_query();
    let body = json!({"dataframe_records": [
        {"customer_id": KEY}, {"customer_id": "unknown"}, {"customer_id": KEY}
    ]});
    let (status, answer, served) = f.call(body).await.unwrap();
    assert_eq!(status, 200);
    assert_eq!(served.as_deref(), Some("features"));
    let found = json!({"spend_30d": SPEND, "visits": 5, "spend_per_visit": SPEND / 5.0});
    assert_eq!(
        answer,
        json!({"outputs": [found, {"spend_30d": null, "visits": null, "spend_per_visit": null}, found]})
    );
    // Each distinct key is read once, from the online table the session names.
    let reads = f.store.reads.lock().unwrap().clone();
    assert_eq!(reads.len(), 1);
    assert_eq!(
        (reads[0].0.as_str(), reads[0].1.as_str()),
        ("db_1", "online.s__customers")
    );
    assert_eq!(
        reads[0].2,
        vec![vec![KEY.to_string()], vec!["unknown".to_string()]]
    );
}

// covers("AC-AI17-45")
#[tokio::test]
async fn the_control_plane_never_sees_a_key_or_a_feature_value() {
    let f = fixture(true).await;
    f.allow_query();
    let body = json!({"dataframe_records": [{"customer_id": KEY}]});
    f.call(body).await.unwrap();
    let log = f.plane_log().await;
    assert!(
        log.contains("feature-session") && log.contains("usage"),
        "{log}"
    );
    assert!(log.contains(r#""served_entity":"features""#), "{log}");
    for value in [KEY, &SPEND.to_string(), "spend_per_visit"] {
        assert!(
            !log.contains(value),
            "{value} reached the control plane: {log}"
        );
    }
}

#[tokio::test]
async fn a_record_without_its_lookup_key_is_invalid_and_reads_nothing() {
    let f = fixture(true).await;
    f.allow_query();
    let err = f
        .call(json!({"dataframe_records": [{"customer": KEY}]}))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AiError::Invalid(m) if m.contains("no field customer_id")),
        "{err:?}"
    );
    assert!(f.store.reads.lock().unwrap().is_empty());
    let err = f.call(json!({"inputs": [1]})).await.unwrap_err();
    assert!(matches!(err, AiError::Invalid(_)), "{err:?}");
}

// covers("AC-AI17-43")
#[tokio::test]
async fn callers_need_can_query_and_the_creator_needs_its_rights() {
    let f = fixture(true).await;
    let body = json!({"dataframe_records": [{"customer_id": KEY}]});
    let err = f.call(body.clone()).await.unwrap_err();
    assert!(matches!(err, AiError::PermissionDenied(_)), "{err:?}");
    assert!(!f.plane_log().await.contains("feature-session"));
    f.allow_query();
    f.plane.lock().unwrap().features = None;
    let err = f.call(body).await.unwrap_err();
    assert!(
        matches!(&err, AiError::PermissionDenied(m) if m.contains("SELECT")),
        "{err:?}"
    );
    assert!(f.store.reads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn without_an_operational_postgres_nothing_is_served() {
    let f = fixture(false).await;
    f.allow_query();
    let err = f
        .call(json!({"dataframe_records": [{"customer_id": KEY}]}))
        .await
        .unwrap_err();
    assert!(matches!(err, AiError::FailedPrecondition(_)), "{err:?}");
}
