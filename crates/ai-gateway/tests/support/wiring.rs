//! The gateway under test, wired to the fakes.

use std::sync::Arc;

use axum::Router;
use uuid::Uuid;

use lake_ai_gateway::adapters::catalog::CatalogChannel;
use lake_ai_gateway::adapters::control::AiChannel;
use lake_ai_gateway::adapters::http::{Services, router};
use lake_ai_gateway::adapters::keys::{API_KEY, StoreKeys};
use lake_ai_gateway::adapters::payload::PayloadFiles;
use lake_ai_gateway::adapters::provider::HttpProvider;
use lake_ai_gateway::adapters::qa_store::ConversationFiles;
use lake_ai_gateway::application::assistant::{AssistantDeps, AssistantService};
use lake_ai_gateway::application::invoke::InvokeService;
use lake_ai_gateway::application::qa::{QaDeps, QaService};
use lake_ai_gateway::application::traces::{TraceDeps, TraceService};
use lake_ai_gateway::application::vector::{VectorDeps, VectorService};
use lake_ai_gateway::application::{Deps, system_clock};
use lake_query_gateway::adapters::cors::CorsPolicy;
use lake_query_gateway::adapters::secret_files::{SecretFiles, SecretKey};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::domain::secrets::{KeyOwner, Namespace, Stamp};

use super::{DATA_KEY, FakeEngine, FakeFga, FakeRows, SECRET};

/// The data plane's secret store under `dir`, where `connection`'s
/// `api_key` option holds SECRET (as putConnectionSecrets stores it).
pub fn provider_keys(dir: &std::path::Path, connections: &[Uuid]) -> StoreKeys {
    let store_key = SecretKey::parse(&"ab".repeat(32)).unwrap();
    let store = SecretFiles::new(dir.join("secrets"), &store_key);
    for connection in connections {
        store
            .write_now(
                &Namespace::Connection(*connection),
                API_KEY,
                SECRET,
                Stamp {
                    owner: KeyOwner::Account(Uuid::new_v4()),
                    updated_at: 1,
                },
            )
            .unwrap();
    }
    StoreKeys::new(Some(store))
}

/// What the gateway under test is wired to.
pub struct Wiring<'a> {
    pub control_url: &'a str,
    pub http: &'a reqwest::Client,
    pub keys: StoreKeys,
    pub fga: Arc<FakeFga>,
    pub engine: Arc<FakeEngine>,
    pub rows: Arc<FakeRows>,
    pub payload_dir: std::path::PathBuf,
}

/// The services every other service builds on.
struct Core {
    gate: TokenGate,
    control: Arc<AiChannel>,
    invoke: Arc<InvokeService>,
}

/// The assistant and the Q&A service, over the catalog channel.
fn catalog_services(
    http: &reqwest::Client,
    control_url: &str,
    qa_dir: std::path::PathBuf,
    core: &Core,
) -> (Arc<AssistantService>, Arc<QaService>) {
    let catalog = Arc::new(CatalogChannel::new(
        http.clone(),
        control_url,
        &format!("{control_url}/api/2.1/unity-catalog"),
        DATA_KEY.to_vec(),
    ));
    let assistant = Arc::new(AssistantService::new(AssistantDeps {
        gate: core.gate.clone(),
        control: catalog.clone(),
        catalog: catalog.clone(),
        invoke: core.invoke.clone(),
        clock: system_clock(),
    }));
    let qa = Arc::new(QaService::new(QaDeps {
        gate: core.gate.clone(),
        control: core.control.clone(),
        defaults: catalog.clone(),
        catalog,
        invoke: core.invoke.clone(),
        store: Arc::new(ConversationFiles::new(qa_dir)),
        clock: system_clock(),
    }));
    (assistant, qa)
}

/// The gateway's router over the fakes.
pub fn wire(w: Wiring<'_>) -> Router {
    let gate = TokenGate::new(DATA_KEY.to_vec());
    let control = Arc::new(AiChannel::new(
        w.http.clone(),
        w.control_url,
        DATA_KEY.to_vec(),
    ));
    let invoke = Arc::new(InvokeService::new(Deps {
        gate: gate.clone(),
        authorizer: w.fga.clone(),
        control: control.clone(),
        keys: Arc::new(w.keys),
        provider: Arc::new(HttpProvider::new(w.http.clone())),
        payloads: Arc::new(PayloadFiles::new(w.payload_dir.clone())),
        rows: w.rows.clone(),
        clock: system_clock(),
        roll: Arc::new(|| 42),
    }));
    let core = Core {
        gate,
        control,
        invoke,
    };
    let qa_dir = w.payload_dir.with_file_name("qa");
    let (assistant, qa) = catalog_services(w.http, w.control_url, qa_dir, &core);
    let traces = Arc::new(TraceService::new(TraceDeps {
        gate: core.gate.clone(),
        authorizer: w.fga.clone(),
        control: core.control.clone(),
        engine: w.engine.clone(),
        rows: w.rows,
        clock: system_clock(),
    }));
    let vector = Arc::new(VectorService::new(VectorDeps {
        gate: core.gate,
        authorizer: w.fga,
        control: core.control,
        engine: w.engine,
        invoke: core.invoke.clone(),
        clock: system_clock(),
    }));
    router(
        Services {
            invoke: core.invoke,
            vector,
            traces,
            assistant,
            qa,
        },
        Arc::new(CorsPolicy::parse("").unwrap()),
    )
}
