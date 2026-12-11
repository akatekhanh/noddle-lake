//! Composition root: load config, build adapters, wire them into services,
//! start the servers. No logic lives here.
//!
//! Phase 2 co-locates the scheduler with the metastore: this process also
//! runs the agent stream server (when configured) and the lease sweeper.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use lake_metastore::adapters::grpc::{self, AgentRegistry, AgentRelay, AgentTls, StreamServices};
use lake_metastore::adapters::http::{AppState, router};
use lake_metastore::adapters::openfga::OpenFga;
use lake_metastore::adapters::postgres::{self, PgJobQueue, PgOutboxRelay, PgUnitOfWorkFactory};
use lake_metastore::adapters::s3::{S3Client, S3Credentials, S3MetadataStore};
use lake_metastore::adapters::signed_grant::SignedGrantVendor;
use lake_metastore::adapters::sts::StsVendor;
use lake_metastore::adapters::tokens::HmacTokens;
use lake_metastore::application::bootstrap::Admins;
use lake_metastore::application::{Deps, Services, Settings};
use lake_metastore::config::{Config, S3Config, StorageConfig};
use lake_metastore::domain::Tenant;
use lake_metastore::ports::system::{RandomIds, SystemClock};
use lake_metastore::ports::{CredentialVendor, MetadataStore};

fn settings(cfg: &Config) -> Settings {
    Settings {
        bucket: cfg.bucket.clone(),
        list_scan_budget: cfg.list_scan_budget,
        fresh_window_secs: 10,
        gateway_url: cfg.scheduler.gateway_url.clone(),
        lease_secs: cfg.scheduler.lease_secs,
        job_token_ttl_secs: cfg.scheduler.job_token_ttl_secs,
        deployment_mode: cfg.mode,
    }
}

async fn object_store(s3_cfg: &S3Config) -> anyhow::Result<S3Client> {
    let s3 = S3Client::new(
        &s3_cfg.endpoint,
        &s3_cfg.region,
        S3Credentials {
            access_key: s3_cfg.access_key.clone(),
            secret_key: s3_cfg.secret_key.clone(),
            session_token: None,
        },
    )?;
    s3.ensure_bucket(&s3_cfg.bucket)
        .await
        .context("object storage bootstrap")?;
    Ok(s3)
}

/// The storage strategies of this deployment mode (P-DEPLOY-01: one binary,
/// the mode is configuration).
struct Storage {
    vendor: Arc<dyn CredentialVendor>,
    metadata: Arc<dyn MetadataStore>,
    /// Hybrid: the relay the agent stream serves.
    relay: Option<Arc<AgentRelay>>,
}

async fn storage(cfg: &Config) -> anyhow::Result<Storage> {
    match &cfg.storage {
        StorageConfig::Direct { s3, sts } => Ok(Storage {
            vendor: Arc::new(StsVendor::new(sts.clone(), s3.clone())?),
            metadata: Arc::new(S3MetadataStore::new(object_store(s3).await?)),
            relay: None,
        }),
        StorageConfig::Hybrid { grant_signing_key } => {
            let relay = Arc::new(AgentRelay::new(Duration::from_secs(15)));
            tracing::info!("hybrid: no storage credential; grants are signed, metadata is relayed");
            Ok(Storage {
                vendor: Arc::new(SignedGrantVendor::from_file(
                    grant_signing_key,
                    cfg.cred_ttl_secs,
                )?),
                metadata: relay.clone(),
                relay: Some(relay),
            })
        }
    }
}

/// Every lease_secs / 3, return expired leases to the queue (or fail them).
fn spawn_sweeper(services: Arc<Services>, every: Duration) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(every);
        loop {
            ticker.tick().await;
            match services.scheduler.sweep().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(expired = n, "lease sweep"),
                Err(e) => tracing::warn!(error = %e, "lease sweep failed"),
            }
        }
    });
}

async fn start_agent_server(
    cfg: &Config,
    services: &Arc<Services>,
    relay: Option<Arc<AgentRelay>>,
    registry: Arc<AgentRegistry>,
) -> anyhow::Result<()> {
    let Some(agent) = &cfg.scheduler.agent else {
        tracing::info!("agent stream server disabled (LAKE_AGENT_SERVER_TLS_* not set)");
        return Ok(());
    };
    let tls = AgentTls::from_files(&agent.cert, &agent.key, &agent.ca)?;
    let stream = StreamServices {
        scheduler: services.scheduler.clone(),
        relay,
        registry,
    };
    let bound = grpc::spawn(agent.listen, tls, stream, Duration::from_secs(1)).await?;
    tracing::info!(listen = %bound, "agent stream server ready");
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cfg = Config::from_env()?;

    let pool = postgres::connect(&cfg.database_url).await?;
    let scheduler_pool = postgres::connect_scheduler(&cfg.database_url).await?;
    let fga = Arc::new(
        OpenFga::connect(&cfg.openfga_url, &pool)
            .await
            .context("OpenFGA bootstrap")?,
    );
    let storage = storage(&cfg).await?;
    let relay = Arc::new(PgOutboxRelay::new(pool.clone(), fga.clone()));
    let tokens = Arc::new(HmacTokens::new(
        cfg.scheduler.token_key.as_deref(),
        cfg.scheduler.data_token_key.as_deref(),
    ));

    let registry = Arc::new(AgentRegistry::new());
    let services = Arc::new(Services::new(Deps {
        uow: Arc::new(PgUnitOfWorkFactory::new(pool.clone())),
        relay: relay.clone(),
        authorizer: fga.clone(),
        vendor: storage.vendor,
        metadata: storage.metadata,
        queue: Arc::new(PgJobQueue::new(scheduler_pool)),
        tokens: tokens.clone(),
        clock: Arc::new(SystemClock),
        ids: Arc::new(RandomIds),
        agents: registry.clone(),
        settings: settings(&cfg),
    }));
    let admins = Admins {
        account: cfg.account_admins.clone(),
        metastore: cfg.metastore_admins.clone(),
    };
    let ms = services
        .bootstrap
        .ensure_metastore(Tenant::dev(), "dev", &admins)
        .await?;
    postgres::backfill_subjects(&pool)
        .await
        .context("backfilling tuple subjects")?;
    relay.spawn_background(Duration::from_secs(2));
    let sweep_every = u64::try_from(cfg.scheduler.lease_secs / 3)
        .unwrap_or(1)
        .max(1);
    spawn_sweeper(services.clone(), Duration::from_secs(sweep_every));
    start_agent_server(&cfg, &services, storage.relay, registry).await?;

    let app = router(AppState {
        services,
        dev_auth: cfg.dev_auth,
        tokens,
    })?;
    let listener = tokio::net::TcpListener::bind(cfg.listen).await?;
    tracing::info!(listen = %cfg.listen, mode = ?cfg.mode, metastore = %ms.id, fga_store = fga.store_id(), "metastore ready");
    axum::serve(listener, app).await?;
    Ok(())
}
