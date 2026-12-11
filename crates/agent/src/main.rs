//! lake-agent: composition root. Reads config, builds the adapters (worker
//! processes, ClickHouse, metastore, mTLS client), wires the executor and
//! dispatcher, and runs the outbound stream. It never listens on a port.

use lake_agent::adapters::clickhouse::ClickHouse;
use lake_agent::adapters::control::runtime::AgentRuntime;
use lake_agent::adapters::control::tls::TlsMaterial;
use lake_agent::adapters::metastore::Metastore;
use lake_agent::adapters::secrets::ReaderPasswords;
use lake_agent::adapters::worker::ProcessWorker;
use lake_agent::application::dispatcher::Dispatcher;
use lake_agent::application::executor::JobExecutor;
use lake_agent::config::AgentConfig;
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let config = AgentConfig::from_env(&|k| std::env::var(k).ok())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let worker = ProcessWorker::new(
        config.worker_bin.clone(),
        Metastore::iceberg_endpoint(&config.metastore_url),
        config.worker_extension_dir.clone(),
    );
    let serving = ClickHouse::new(
        http.clone(),
        config.clickhouse.clone(),
        ReaderPasswords::new(config.serving_secret_dir.clone()),
    );
    let tables = Metastore::new(http, &config.metastore_url);
    let executor = JobExecutor::new(
        Arc::new(worker),
        Arc::new(serving),
        Arc::new(tables),
        config.work_root.clone(),
    );
    let tls = TlsMaterial::load(&config.tls)?;
    let dispatcher = Dispatcher::new(config.slots, env!("CARGO_PKG_VERSION"));
    tracing::info!(control = %config.control_url, slots = config.slots, "lake-agent dialing out");
    AgentRuntime::new(config.control_url, tls, Arc::new(executor), dispatcher)
        .run()
        .await;
    Ok(())
}
