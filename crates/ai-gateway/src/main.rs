//! lake-ai-gateway: composition root. Reads config, builds the OpenFGA,
//! control channel, provider, provider keys (the data plane's secret
//! store), payload log, DuckDB, lake-table writer and catalog adapters,
//! wires the invoke, vector, trace, SQL assistant and Q&A space services,
//! the MCP servers and (phase 17) agents, evaluation and the review app,
//! and serves HTTP.

use std::sync::Arc;

use lake_ai_gateway::adapters::agent_tools::McpTools;
use lake_ai_gateway::adapters::catalog::CatalogChannel;
use lake_ai_gateway::adapters::control::AiChannel;
use lake_ai_gateway::adapters::http::{Services, router};
use lake_ai_gateway::adapters::http_agents::{AgentRoutes, agents_router};
use lake_ai_gateway::adapters::http_mcp::mcp_router;
use lake_ai_gateway::adapters::keys::StoreKeys;
use lake_ai_gateway::adapters::lake_rows::{LakeWriter, WriterConfig};
use lake_ai_gateway::adapters::mcp_backend::{HttpMcpBackend, McpConfig};
use lake_ai_gateway::adapters::payload::PayloadFiles;
use lake_ai_gateway::adapters::provider::HttpProvider;
use lake_ai_gateway::adapters::qa_store::ConversationFiles;
use lake_ai_gateway::application::agents::{AgentDeps, AgentService};
use lake_ai_gateway::application::assistant::{AssistantDeps, AssistantService};
use lake_ai_gateway::application::eval::{EvalDeps, EvalService};
use lake_ai_gateway::application::invoke::InvokeService;
use lake_ai_gateway::application::mcp::{McpDeps, McpService};
use lake_ai_gateway::application::qa::{QaDeps, QaService};
use lake_ai_gateway::application::review::{ReviewDeps, ReviewService};
use lake_ai_gateway::application::traces::{TraceDeps, TraceService};
use lake_ai_gateway::application::vector::{VectorDeps, VectorService};
use lake_ai_gateway::application::{Deps, random_roll, system_clock};
use lake_ai_gateway::config::AiGatewayConfig;
use lake_ai_gateway::ports::{Authorizer, ControlPlane, LakeRows};
use lake_query_gateway::adapters::duckdb::DuckDbEngine;
use lake_query_gateway::adapters::openfga::OpenFga;
use lake_query_gateway::adapters::secret_files::{SecretFiles, SecretKey};
use lake_query_gateway::application::gate::TokenGate;

/// Provider keys from the data plane's secret store (the query gateway's
/// files and key); without a key file, no connection has a key here.
fn provider_keys(config: &AiGatewayConfig) -> anyhow::Result<StoreKeys> {
    let Some(path) = &config.secret_key_file else {
        tracing::warn!("LAKE_SECRET_STORE_KEY_FILE is not set: no provider key is available");
        return Ok(StoreKeys::new(None));
    };
    let key = SecretKey::from_file(path)?;
    Ok(StoreKeys::new(Some(SecretFiles::new(
        config.secret_dir.clone(),
        &key,
    ))))
}

/// Verifies data tokens of the served account.
fn token_gate(config: &AiGatewayConfig) -> TokenGate {
    TokenGate::new(config.data_token_key.clone())
        .pinned_to(config.account_id)
        .with_bootstrap_account(config.openfga_store.is_some())
}

/// The SQL assistant (phase 15) and Q&A spaces (phase 16): catalog reads
/// as the caller, calls through the invoke service; conversations in the
/// data plane's state directory.
fn assistant_and_qa(
    config: &AiGatewayConfig,
    (http, gate): (reqwest::Client, &TokenGate),
    invoke: &Arc<InvokeService>,
    channel: Arc<AiChannel>,
) -> (Arc<AssistantService>, Arc<QaService>) {
    let catalog = Arc::new(CatalogChannel::new(
        http,
        &config.metastore_url,
        &config.uc_url,
        config.data_token_key.clone(),
    ));
    let assistant = Arc::new(AssistantService::new(AssistantDeps {
        gate: gate.clone(),
        control: catalog.clone(),
        catalog: catalog.clone(),
        invoke: invoke.clone(),
        clock: system_clock(),
    }));
    let qa = Arc::new(QaService::new(QaDeps {
        gate: gate.clone(),
        control: channel,
        defaults: catalog.clone(),
        catalog,
        invoke: invoke.clone(),
        store: Arc::new(ConversationFiles::new(config.state_dir.join("qa"))),
        clock: system_clock(),
    }));
    (assistant, qa)
}

/// Feature serving (phase 17, P17c): needs the data plane's operational
/// Postgres (LAKE_OLTP_*), else feature specs are not served here.
fn feature_serving(config: &AiGatewayConfig, services: &Services) -> anyhow::Result<()> {
    let channel = Arc::new(AiChannel::new(
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()?,
        &config.metastore_url,
        config.data_token_key.clone(),
    ));
    let env = |k: &str| std::env::var(k).ok();
    match lake_ai_gateway::adapters::features::backends(channel, &env)? {
        Some(b) => services.invoke.set_feature_backends(b),
        None => tracing::warn!("LAKE_OLTP_* is not set: feature serving endpoints are not served"),
    }
    Ok(())
}

/// The lake-table rows writer the gateway appends inference rows through.
fn lake_rows(config: &AiGatewayConfig) -> Arc<dyn LakeRows> {
    Arc::new(LakeWriter::spawn(WriterConfig::new(
        &config.catalog_url,
        &config.storage_prefix,
        config.extension_dir.clone(),
        config.scratch_dir.clone(),
    )))
}

/// The DuckDB engine the trace and vector services read through.
fn duckdb_engine(config: &AiGatewayConfig) -> Arc<DuckDbEngine> {
    Arc::new(DuckDbEngine::new(
        &config.catalog_url,
        &config.storage_prefix,
        config.extension_dir.clone(),
        config.scratch_dir.clone(),
    ))
}

/// The services, wired to their adapters.
fn services(config: &AiGatewayConfig) -> anyhow::Result<Services> {
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let gate = token_gate(config);
    let authorizer: Arc<dyn Authorizer> = Arc::new(OpenFga::new(
        http.clone(),
        &config.openfga_url,
        config.openfga_store.as_deref(),
    ));
    let channel = Arc::new(AiChannel::new(
        http.clone(),
        &config.metastore_url,
        config.data_token_key.clone(),
    ));
    let control: Arc<dyn ControlPlane> = channel.clone();
    let rows = lake_rows(config);
    let invoke = Arc::new(InvokeService::new(Deps {
        gate: gate.clone(),
        authorizer: authorizer.clone(),
        control: control.clone(),
        keys: Arc::new(provider_keys(config)?),
        provider: Arc::new(HttpProvider::new(http.clone())),
        payloads: Arc::new(PayloadFiles::new(config.payload_dir.clone())),
        rows: rows.clone(),
        clock: system_clock(),
        roll: random_roll(),
    }));
    let engine = duckdb_engine(config);
    let traces = Arc::new(TraceService::new(TraceDeps {
        gate: gate.clone(),
        authorizer: authorizer.clone(),
        control: control.clone(),
        engine: engine.clone(),
        rows,
        clock: system_clock(),
    }));
    let (assistant, qa) = assistant_and_qa(config, (http, &gate), &invoke, channel);
    let vector = Arc::new(VectorService::new(VectorDeps {
        gate,
        authorizer,
        control,
        engine,
        invoke: invoke.clone(),
        clock: system_clock(),
    }));
    Ok(Services {
        invoke,
        vector,
        traces,
        assistant,
        qa,
    })
}

/// The managed MCP servers (phase 16): vector search through the vector
/// service; catalog sessions, listings, statements and Q&A spaces through
/// the platform's HTTP APIs as the caller; its own rows writer for the
/// governing endpoint's inference tables.
fn mcp(config: &AiGatewayConfig, services: &Services) -> anyhow::Result<Arc<McpService>> {
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let mcp_config = McpConfig::from_env(
        &|k| std::env::var(k).ok(),
        &config.metastore_url,
        &config.uc_url,
        &config.listen,
    )
    .map_err(anyhow::Error::msg)?;
    let settings = mcp_config.settings;
    let sessions = Arc::new(CatalogChannel::new(
        http.clone(),
        &config.metastore_url,
        &config.uc_url,
        config.data_token_key.clone(),
    ));
    Ok(Arc::new(McpService::new(McpDeps {
        gate: token_gate(config),
        authorizer: Arc::new(OpenFga::new(
            http.clone(),
            &config.openfga_url,
            config.openfga_store.as_deref(),
        )),
        control: Arc::new(AiChannel::new(
            http.clone(),
            &config.metastore_url,
            config.data_token_key.clone(),
        )),
        backend: Arc::new(HttpMcpBackend::new(http, mcp_config, sessions)),
        vector: services.vector.clone(),
        rows: Arc::new(LakeWriter::spawn(WriterConfig::new(
            &config.catalog_url,
            &config.storage_prefix,
            config.extension_dir.clone(),
            config.scratch_dir.clone(),
        ))),
        clock: system_clock(),
        settings,
    })))
}

/// Agents, evaluation scoring and the review app (phase 17): agents run
/// their tools through the MCP service as the caller and register with the
/// invoke service, so chat calls to an agent endpoint run its loop.
fn agents(
    config: &AiGatewayConfig,
    services: &Services,
    mcp: Arc<McpService>,
) -> anyhow::Result<(Arc<AgentService>, AgentRoutes)> {
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let rows: Arc<dyn LakeRows> = Arc::new(LakeWriter::spawn(WriterConfig::new(
        &config.catalog_url,
        &config.storage_prefix,
        config.extension_dir.clone(),
        config.scratch_dir.clone(),
    )));
    let agents = AgentService::new(AgentDeps {
        invoke: services.invoke.clone(),
        tools: Arc::new(McpTools::new(mcp)),
        rows: rows.clone(),
        clock: system_clock(),
    });
    let eval = Arc::new(EvalService::new(EvalDeps {
        invoke: services.invoke.clone(),
        clock: system_clock(),
    }));
    let review = Arc::new(ReviewService::new(ReviewDeps {
        gate: token_gate(config),
        authorizer: Arc::new(OpenFga::new(
            http.clone(),
            &config.openfga_url,
            config.openfga_store.as_deref(),
        )),
        control: Arc::new(AiChannel::new(
            http,
            &config.metastore_url,
            config.data_token_key.clone(),
        )),
        engine: Arc::new(DuckDbEngine::new(
            &config.catalog_url,
            &config.storage_prefix,
            config.extension_dir.clone(),
            config.scratch_dir.clone(),
        )),
        rows,
        clock: system_clock(),
    }));
    Ok((agents, AgentRoutes { eval, review }))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let config = AiGatewayConfig::from_env(&|k| std::env::var(k).ok())?;
    let services = services(&config)?;
    feature_serving(&config, &services)?;
    let mcp = mcp(&config, &services)?;
    // Kept alive for the process: the invoke service holds it weakly.
    let (_agents, agent_routes) = agents(&config, &services, mcp.clone())?;
    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    tracing::info!(listen = %config.listen, cors = config.cors.is_enabled(), account = ?config.account_id, "lake-ai-gateway serving");
    let cors = Arc::new(config.cors.clone());
    let app = router(services, cors.clone())
        .merge(mcp_router(mcp, cors.clone()))
        .merge(agents_router(agent_routes, cors));
    axum::serve(listener, app).await?;
    Ok(())
}
