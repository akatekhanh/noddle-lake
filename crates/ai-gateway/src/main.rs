//! lake-ai-gateway: composition root. Reads config, builds the OpenFGA,
//! control channel, provider, provider keys (the data plane's secret
//! store), payload log and DuckDB adapters, wires the invoke and vector
//! services and serves HTTP.

use std::sync::Arc;

use lake_ai_gateway::adapters::control::AiChannel;
use lake_ai_gateway::adapters::http::{Services, router};
use lake_ai_gateway::adapters::keys::StoreKeys;
use lake_ai_gateway::adapters::payload::PayloadFiles;
use lake_ai_gateway::adapters::provider::HttpProvider;
use lake_ai_gateway::application::invoke::InvokeService;
use lake_ai_gateway::application::vector::{VectorDeps, VectorService};
use lake_ai_gateway::application::{Deps, random_roll, system_clock};
use lake_ai_gateway::config::AiGatewayConfig;
use lake_ai_gateway::ports::{Authorizer, ControlPlane};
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let config = AiGatewayConfig::from_env(&|k| std::env::var(k).ok())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let gate = TokenGate::new(config.data_token_key.clone())
        .pinned_to(config.account_id)
        .with_bootstrap_account(config.openfga_store.is_some());
    let authorizer: Arc<dyn Authorizer> = Arc::new(OpenFga::new(
        http.clone(),
        &config.openfga_url,
        config.openfga_store.as_deref(),
    ));
    let control: Arc<dyn ControlPlane> = Arc::new(AiChannel::new(
        http.clone(),
        &config.metastore_url,
        config.data_token_key.clone(),
    ));
    let invoke = Arc::new(InvokeService::new(Deps {
        gate: gate.clone(),
        authorizer: authorizer.clone(),
        control: control.clone(),
        keys: Arc::new(provider_keys(&config)?),
        provider: Arc::new(HttpProvider::new(http)),
        payloads: Arc::new(PayloadFiles::new(config.payload_dir.clone())),
        clock: system_clock(),
        roll: random_roll(),
    }));
    let engine = DuckDbEngine::new(
        &config.catalog_url,
        &config.storage_prefix,
        config.extension_dir.clone(),
        config.scratch_dir.clone(),
    );
    let vector = Arc::new(VectorService::new(VectorDeps {
        gate,
        authorizer,
        control,
        engine: Arc::new(engine),
        invoke: invoke.clone(),
        clock: system_clock(),
    }));
    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    tracing::info!(listen = %config.listen, cors = config.cors.is_enabled(), account = ?config.account_id, "lake-ai-gateway serving");
    let cors = Arc::new(config.cors.clone());
    axum::serve(listener, router(Services { invoke, vector }, cors)).await?;
    Ok(())
}
