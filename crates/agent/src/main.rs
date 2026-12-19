//! lake-agent: composition root. Reads config, builds the adapters (worker
//! processes, ClickHouse, metastore, OLTP Postgres, mTLS client), wires the
//! executor and dispatcher, and runs the outbound stream. In hybrid it also
//! holds the storage identities: it starts the loopback-only catalog proxy
//! its workers attach, and serves the metastore's metadata relay. It never
//! listens on a non-loopback address.

use lake_agent::adapters::ai_gateway::AiGateway;
use lake_agent::adapters::backups::{DirBackups, S3Backups};
use lake_agent::adapters::clickhouse::ClickHouse;
use lake_agent::adapters::control::runtime::AgentRuntime;
use lake_agent::adapters::control::tls::TlsMaterial;
use lake_agent::adapters::faults::{ExitAfterLakeCommit, SlowBackfill};
use lake_agent::adapters::kafka::KafkaBroker;
use lake_agent::adapters::kafka::secrets::StoreSecrets;
use lake_agent::adapters::metastore::Metastore;
use lake_agent::adapters::payload_spool::PayloadDir;
use lake_agent::adapters::proxy::grant::GrantVerifier;
use lake_agent::adapters::proxy::{CatalogProxy, listen};
use lake_agent::adapters::secrets::ReaderPasswords;
use lake_agent::adapters::statement_log::StatementLogDir;
use lake_agent::adapters::storage::s3::S3Files;
use lake_agent::adapters::storage::sts::StsMinter;
use lake_agent::adapters::worker::ProcessWorker;
use lake_agent::application::dispatcher::Dispatcher;
use lake_agent::application::executor::JobExecutor;
use lake_agent::application::purge::PurgeJobs;
use lake_agent::config::{AgentConfig, HybridConfig};
use lake_agent::ports::purge::PrefixStore;
use lake_agent::ports::{BackupStore, MetadataFiles};
use lake_oltp::adapters::StaticServer;
use std::sync::Arc;

/// Hybrid: what the agent adds when the control plane holds no storage credential.
struct Hybrid {
    /// The workers' Iceberg REST base: the loopback catalog proxy.
    catalog_base: String,
    metadata: Arc<dyn MetadataFiles>,
}

async fn start_hybrid(config: &AgentConfig, hybrid: &HybridConfig) -> anyhow::Result<Hybrid> {
    let verifier = GrantVerifier::from_file(&hybrid.grant_public_key)?;
    let minter = Arc::new(StsMinter::new(hybrid.storage.clone()));
    let proxy = Arc::new(CatalogProxy::new(&config.metastore_url, verifier, minter));
    let bound = listen::serve(proxy, hybrid.proxy_listen.port()).await?;
    tracing::info!(proxy = %bound, "hybrid: loopback catalog proxy ready");
    Ok(Hybrid {
        catalog_base: format!("http://{bound}"),
        metadata: Arc::new(S3Files::new(hybrid.storage.clone())),
    })
}

/// Backups go to the data plane's bucket when the agent holds its storage
/// identity (hybrid), to LAKE_OLTP_BACKUP_DIR otherwise.
fn backup_store(config: &AgentConfig) -> Arc<dyn BackupStore> {
    match &config.hybrid {
        Some(h) => Arc::new(S3Backups(S3Files::new(h.storage.clone()))),
        None => Arc::new(DirBackups::new(config.backup_dir.clone())),
    }
}

/// workspace_purge (ADR-039): the serving engine always; the plane's bucket
/// only where the agent holds its storage identity (hybrid).
fn purge_jobs(config: &AgentConfig, serving: Arc<ClickHouse>) -> PurgeJobs {
    let storage = config.hybrid.as_ref().map(|h| {
        let store: Arc<dyn PrefixStore> = Arc::new(S3Files::new(h.storage.clone()));
        (h.storage.bucket.clone(), store)
    });
    PurgeJobs { storage, serving }
}

fn executor(config: &AgentConfig, catalog_base: &str) -> anyhow::Result<JobExecutor> {
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let worker = ProcessWorker::new(
        config.worker_bin.clone(),
        Metastore::iceberg_endpoint(catalog_base),
        config.worker_extension_dir.clone(),
    )
    .with_ai_gateway(&config.ai_gateway_url);
    let serving = Arc::new(ClickHouse::new(
        http.clone(),
        config.clickhouse.clone(),
        ReaderPasswords::new(config.serving_secret_dir.clone()),
    ));
    let tables = Metastore::new(http.clone(), &config.metastore_url);
    // vector_sync is always offered: vector-column indexes need no gateway,
    // and an unreachable gateway fails a text index retryably.
    let embedder = AiGateway::new(http, &config.ai_gateway_url);
    let mut executor = JobExecutor::new(
        Arc::new(worker),
        serving.clone(),
        Arc::new(tables),
        config.work_root.clone(),
    )
    .with_embedder(Arc::new(embedder))
    .with_purge(purge_jobs(config, serving));
    if let Some(dir) = config.payload_dir.clone() {
        executor = executor.with_spool(Arc::new(PayloadDir::new(dir)));
    }
    // The statement log: read by query.history exports, written with the
    // statements of sql jobs (AC-INS-01).
    let statement_log = Arc::new(StatementLogDir::new(config.history_dir.clone()));
    executor = executor
        .with_archive(statement_log.clone())
        .with_journal(statement_log);
    // stream_ingest (ADR-031): the agent dials brokers itself; SASL
    // passwords come from the data plane's secret store.
    if config.secret_key_file.is_none() {
        tracing::warn!("LAKE_SECRET_STORE_KEY_FILE is not set: SASL brokers cannot be read");
    }
    let secrets = StoreSecrets::open(&config.secret_dir, config.secret_key_file.as_deref())
        .map_err(anyhow::Error::msg)?;
    executor = executor.with_broker(Arc::new(KafkaBroker::default()), Arc::new(secrets));
    if let Some(oltp) = config.oltp.clone() {
        let server = Arc::new(StaticServer::new(oltp));
        executor = executor
            .with_oltp(server.clone())
            .with_daily(server, backup_store(config));
    }
    match config.test_fault.as_deref() {
        Some("exit_after_lake_commit") => {
            executor = executor.with_faults(Arc::new(ExitAfterLakeCommit));
        }
        Some("slow_backfill") => executor = executor.with_faults(Arc::new(SlowBackfill)),
        _ => {}
    }
    Ok(executor)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let config = AgentConfig::from_env(&|k| std::env::var(k).ok())?;
    let hybrid = match &config.hybrid {
        Some(settings) => Some(start_hybrid(&config, settings).await?),
        None => None,
    };
    let catalog_base = hybrid
        .as_ref()
        .map_or(config.metastore_url.as_str(), |h| h.catalog_base.as_str());
    let executor = executor(&config, catalog_base)?;
    let tls = TlsMaterial::load(&config.tls)?;
    let dispatcher =
        Dispatcher::new(config.slots, env!("CARGO_PKG_VERSION")).with_kinds(executor.kinds());
    tracing::info!(control = %config.control_url, slots = config.slots, hybrid = hybrid.is_some(), "lake-agent dialing out");
    let mut runtime = AgentRuntime::new(config.control_url, tls, Arc::new(executor), dispatcher);
    if let Some(h) = hybrid {
        runtime = runtime.with_metadata_relay(h.metadata);
    }
    runtime.run().await;
    Ok(())
}
