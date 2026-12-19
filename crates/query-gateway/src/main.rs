//! lake-query-gateway: composition root. Reads config, builds the OpenFGA,
//! metastore, ClickHouse, DuckDB and operational Postgres adapters, wires
//! the query, statement, credential and secret services, starts the sweep
//! of deleted secret namespaces and serves HTTP.

use lake_oltp::adapters::StaticServer;
use lake_oltp::ports::DatabaseAdmin;
use lake_query_gateway::adapters::clickhouse::ClickHouse;
use lake_query_gateway::adapters::control::ControlChannel;
use lake_query_gateway::adapters::duckdb::DuckDbEngine;
use lake_query_gateway::adapters::duckdb_listing::DuckDbLister;
use lake_query_gateway::adapters::history_file::HistoryFile;
use lake_query_gateway::adapters::http::{Services, router};
use lake_query_gateway::adapters::metastore::Metastore;
use lake_query_gateway::adapters::oltp_logins::OltpLogins;
use lake_query_gateway::adapters::openfga::OpenFga;
use lake_query_gateway::adapters::secret_files::{NoSecretStore, SecretFiles, SecretKey};
use lake_query_gateway::application::credentials::CredentialService;
use lake_query_gateway::application::federation::Federation;
use lake_query_gateway::application::foreign_sync::ForeignLister;
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::application::instance_reads::InstanceReads;
use lake_query_gateway::application::query::QueryService;
use lake_query_gateway::application::secret_sweep::SecretSweeper;
use lake_query_gateway::application::secrets::SecretService;
use lake_query_gateway::application::statements::{Clock, StatementDeps, StatementService};
use lake_query_gateway::config::GatewayConfig;
use lake_query_gateway::ports::secrets::{SecretDataKeys, SecretStore};
use lake_query_gateway::ports::warehouse::{ControlPlane, LoginIssuer};
use lake_query_gateway::ports::{Authorizer, PolicySource};
use lake_worker::ai_sql::HttpTransport;
use std::sync::Arc;

fn clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    })
}

/// Logins on operational Postgres (generateDatabaseCredential), and read
/// logins on instances' databases for their catalogs (ADR-032 part 3) when
/// this data plane has one.
fn oltp_logins(config: &GatewayConfig) -> (Arc<OltpLogins>, Option<Arc<InstanceReads>>) {
    let s = &config.statements;
    let admin = s
        .oltp
        .clone()
        .map(|c| Arc::new(StaticServer::new(c)) as Arc<dyn DatabaseAdmin>);
    let logins = Arc::new(OltpLogins::new(admin, s.oltp_host.clone(), s.oltp_port));
    let issuer: Arc<dyn LoginIssuer> = logins.clone();
    let reads = s
        .oltp
        .is_some()
        .then(|| Arc::new(InstanceReads::new(issuer, clock())));
    (logins, reads)
}

/// The warehouse engine, with the AI functions when an AI gateway is set.
fn warehouse_engine(s: &lake_query_gateway::config::statements::StatementConfig) -> DuckDbEngine {
    let engine = DuckDbEngine::new(
        &s.catalog_url,
        &s.storage_prefix,
        s.extension_dir.clone(),
        s.scratch_dir.clone(),
    );
    let transport = s
        .ai_url
        .as_deref()
        .ok_or_else(|| "LAKE_GATEWAY_AI_URL=off".to_string())
        .and_then(HttpTransport::new);
    match transport {
        Ok(t) => engine.with_ai(Arc::new(t), s.ai_limits),
        Err(why) => {
            tracing::warn!("AI functions are off: {why}");
            engine
        }
    }
}

/// The statement and credential services.
fn warehouse_services(
    config: &GatewayConfig,
    http: reqwest::Client,
    authorizer: Arc<dyn Authorizer>,
    federation: Federation,
    logins: Arc<OltpLogins>,
) -> (StatementService, CredentialService) {
    let s = &config.statements;
    let gate = TokenGate::new(config.data_token_key.clone())
        .pinned_to(config.account_id)
        .with_bootstrap_account(config.openfga_store.is_some());
    let control: Arc<dyn ControlPlane> = Arc::new(ControlChannel::new(
        http,
        &config.metastore_url,
        config.data_token_key.clone(),
    ));
    let engine = warehouse_engine(s);
    let statements = StatementService::new(StatementDeps {
        gate: gate.clone(),
        authorizer: authorizer.clone(),
        control: control.clone(),
        engine: Arc::new(engine),
        log: Arc::new(HistoryFile::new(s.history_dir.clone())),
        clock: clock(),
        ttl: s.ttl,
    })
    .with_federation(federation);
    let credentials = CredentialService::new(gate, authorizer, control, logins, clock());
    (statements, credentials)
}

/// The data plane's secret store: values encrypted in the configured
/// directory, or refused when no key file is configured.
fn secret_store(config: &GatewayConfig) -> anyhow::Result<Option<Arc<SecretFiles>>> {
    let Some(path) = &config.secret_key_file else {
        tracing::warn!("LAKE_SECRET_STORE_KEY_FILE is not set: putSecret is refused");
        return Ok(None);
    };
    let key = SecretKey::from_file(path)?;
    Ok(Some(Arc::new(SecretFiles::new(
        config.secret_dir.clone(),
        &key,
    ))))
}

/// The secret service over `store` (None: every call is refused).
fn secret_service(
    config: &GatewayConfig,
    channel: Arc<ControlChannel>,
    authorizer: Arc<dyn Authorizer>,
    store: Option<Arc<SecretFiles>>,
) -> SecretService {
    let store: Arc<dyn SecretStore> = match store {
        Some(files) => files,
        None => Arc::new(NoSecretStore),
    };
    let gate = TokenGate::new(config.data_token_key.clone())
        .pinned_to(config.account_id)
        .with_bootstrap_account(config.openfga_store.is_some());
    SecretService::new(gate, authorizer, channel, store, clock())
}

/// List foreign catalogs' remote databases every LAKE_FOREIGN_SYNC_SECS
/// (ADR-032), with the connection passwords in `store`.
fn spawn_foreign_lister(
    config: &GatewayConfig,
    channel: Arc<ControlChannel>,
    store: Option<Arc<dyn SecretStore>>,
    instances: Option<Arc<InstanceReads>>,
) {
    if config.foreign_sync_secs == 0 {
        return;
    }
    let lister = DuckDbLister::new(config.statements.extension_dir.clone());
    let lister = ForeignLister::new(channel, Arc::new(lister), store, config.account_id)
        .with_instances(instances);
    let every = std::time::Duration::from_secs(config.foreign_sync_secs);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            match lister.run_once().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(listed = n, "foreign catalogs listed"),
                Err(e) => tracing::warn!("foreign catalog listing failed: {e}"),
            }
        }
    });
}

/// Sweep deleted scopes' and connections' values and purged accounts'
/// data keys every LAKE_SECRET_SWEEP_SECS, when this data plane stores
/// secrets (without a store there is neither a value nor a key to remove).
fn spawn_sweeper(config: &GatewayConfig, channel: Arc<ControlChannel>, store: Arc<SecretFiles>) {
    if config.secret_sweep_secs == 0 {
        return;
    }
    let keys: Arc<dyn SecretDataKeys> = store.clone();
    let sweeper = SecretSweeper::new(channel, store, keys, config.account_id);
    let every = std::time::Duration::from_secs(config.secret_sweep_secs);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            match sweeper.sweep().await {
                Ok(swept) if swept.is_empty() => {}
                Ok(swept) => tracing::info!(
                    removed = swept.purged,
                    shredded = swept.shredded,
                    "deleted secret namespaces and account keys swept"
                ),
                Err(e) => tracing::warn!("secret sweep failed: {e}"),
            }
        }
    });
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let config = GatewayConfig::from_env(&|k| std::env::var(k).ok())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    let authorizer: Arc<dyn Authorizer> = Arc::new(OpenFga::new(
        http.clone(),
        &config.openfga_url,
        config.openfga_store.as_deref(),
    ));
    let policies: Arc<dyn PolicySource> =
        Arc::new(Metastore::new(http.clone(), &config.metastore_url));
    let engine = ClickHouse::new(
        http.clone(),
        &config.clickhouse_url,
        config.serving_secret_dir.clone(),
    );
    let query = QueryService::new(
        config.data_token_key.clone(),
        authorizer.clone(),
        policies.clone(),
        Arc::new(engine),
    )
    .pinned_to(config.account_id)
    .with_bootstrap_account(config.openfga_store.is_some());
    let channel = Arc::new(ControlChannel::new(
        http.clone(),
        &config.metastore_url,
        config.data_token_key.clone(),
    ));
    let store = secret_store(&config)?;
    if let Some(files) = &store {
        spawn_sweeper(&config, channel.clone(), files.clone());
    }
    let stored = store.clone().map(|s| s as Arc<dyn SecretStore>);
    let (logins, instances) = oltp_logins(&config);
    spawn_foreign_lister(&config, channel.clone(), stored.clone(), instances.clone());
    let federation = Federation {
        policies,
        secrets: stored,
        instances,
    };
    let secrets = secret_service(&config, channel, authorizer.clone(), store);
    let (statements, credentials) =
        warehouse_services(&config, http, authorizer, federation, logins);
    let services = Services {
        query: Arc::new(query),
        statements: Arc::new(statements),
        credentials: Arc::new(credentials),
        secrets: Arc::new(secrets),
    };
    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    tracing::info!(listen = %config.listen, cors = config.cors.is_enabled(), account = ?config.account_id, "lake-query-gateway serving");
    let cors = Arc::new(config.cors.clone());
    axum::serve(listener, router(services, cors)).await?;
    Ok(())
}
