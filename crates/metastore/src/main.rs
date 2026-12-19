//! Composition root: load config, build adapters, wire them into services,
//! start the servers. No logic lives here.
//!
//! Phase 2 co-locates the scheduler with the metastore: this process also
//! runs the agent stream server (when configured) and the lease sweeper.
//! Phase 5 (ADR-024): storage is routed per account mode, the bootstrap
//! account is ensured at startup, and a byoc deployment pulls its record
//! from the platform.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use lake_catalog::ports::{CredentialVendor, MetadataStore};
use lake_kernel::domain::Tenant;
use lake_kernel::ports::system::{RandomIds, SystemClock};
use lake_metastore::adapters::billing_config;
use lake_metastore::adapters::grpc::{self, AgentRegistry, AgentRelay, AgentTls, StreamServices};
use lake_metastore::adapters::http::{AppState, router};
use lake_metastore::adapters::identity_provider;
use lake_metastore::adapters::openfga::OpenFga;
use lake_metastore::adapters::platform_link::HttpPlatformLink;
use lake_metastore::adapters::postgres::{
    self, PgAccounts, PgAuditLog, PgComputeFleet, PgDataPlanes, PgJobQueue, PgOltpFleet,
    PgOutboxRelay, PgQualitySchedule, PgSystemTables, PgUnitOfWorkFactory, PgWorkflowSchedule,
};
use lake_metastore::adapters::purge_wiring::{self, PurgeWiring};
use lake_metastore::adapters::s3::{S3Client, S3Credentials, S3MetadataStore};
use lake_metastore::adapters::signed_grant::SignedGrantVendor;
use lake_metastore::adapters::storage_router::{StoragePath, StorageRouter};
use lake_metastore::adapters::sts::StsVendor;
use lake_metastore::adapters::timezone::SystemTimeZones;
use lake_metastore::adapters::tokens::HmacTokens;
use lake_metastore::application::bootstrap::Admins;
use lake_metastore::application::tenancy::provisioning::BootstrapAccount;
use lake_metastore::application::{
    Deps, PlatformPorts, Services, Settings, TenancyPorts, TenancySettings,
};
use lake_metastore::config::{Config, DeploymentMode, PlatformLinkConfig, S3Config, StorageConfig};
use lake_metastore::domain::platform_ops::staff::StaffDirectory;
use lake_metastore::domain::tenancy::{bootstrap_account_id, bootstrap_workspace_id};
use lake_metastore::ports::{AccountStore, DataPlaneStore, UnitOfWorkFactory};

/// The bootstrap account's tenant: LAKE_ACCOUNT_NAME's (`dev` keeps the
/// phase-1 ids), or the account a byoc deployment serves.
fn bootstrap_tenant(cfg: &Config) -> Tenant {
    let account_id = match &cfg.tenancy.platform {
        Some(link) => link.account_id,
        None => bootstrap_account_id(&cfg.tenancy.account_name),
    };
    Tenant {
        account_id,
        workspace_id: bootstrap_workspace_id(account_id),
    }
}

fn tenancy_settings(cfg: &Config) -> TenancySettings {
    TenancySettings {
        platform_admins: cfg.tenancy.platform_admins.clone(),
        bootstrap: bootstrap_tenant(cfg),
        hosts_hybrid: cfg.hybrid_grant_key.is_some(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        staff: StaffDirectory {
            platform_admins: Vec::new(),
            billing_admins: cfg.tenancy.billing_admins.clone(),
            support: cfg.tenancy.support_staff.clone(),
            viewers: cfg.tenancy.platform_viewers.clone(),
        },
    }
}

fn settings(cfg: &Config) -> Settings {
    Settings {
        bucket: cfg.bucket.clone(),
        list_scan_budget: cfg.list_scan_budget,
        fresh_window_secs: 10,
        gateway_url: cfg.scheduler.gateway_url.clone(),
        ai_gateway_url: cfg.scheduler.ai_gateway_url.clone(),
        lease_secs: cfg.scheduler.lease_secs,
        job_token_ttl_secs: cfg.scheduler.job_token_ttl_secs,
        deployment_mode: cfg.mode,
        system_export_interval_secs: cfg.scheduler.system_export_interval_secs,
        audit_retention_days: cfg.scheduler.audit_retention_days,
        public_url: cfg.public_url.clone(),
        tenancy: tenancy_settings(cfg),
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

/// The storage strategies of this process (P-DEPLOY-01: one binary, the
/// mode is configuration), routed per account mode (ADR-024).
struct Storage {
    vendor: Arc<dyn CredentialVendor>,
    metadata: Arc<dyn MetadataStore>,
    /// Hybrid accounts: the relay the agent stream serves.
    relay: Option<Arc<AgentRelay>>,
}

/// Signed grants and the relay through the workspace's own agents.
fn hybrid_path(
    key_file: &str,
    ttl: u32,
    planes: Arc<dyn DataPlaneStore>,
) -> anyhow::Result<(StoragePath, Arc<AgentRelay>)> {
    let relay = Arc::new(AgentRelay::new(Duration::from_secs(15)).with_planes(planes));
    let path = StoragePath {
        vendor: Arc::new(SignedGrantVendor::from_file(key_file, ttl)?),
        metadata: relay.clone(),
    };
    Ok((path, relay))
}

/// In a saas process, the path of its hybrid accounts (when a grant
/// signing key is set).
fn saas_hybrid_path(
    cfg: &Config,
    planes: Arc<dyn DataPlaneStore>,
) -> anyhow::Result<Option<(StoragePath, Arc<AgentRelay>)>> {
    let Some(key) = &cfg.hybrid_grant_key else {
        return Ok(None);
    };
    tracing::info!("saas: hybrid accounts get signed grants and relayed metadata");
    Ok(Some(hybrid_path(key, cfg.cred_ttl_secs, planes)?))
}

async fn storage(
    cfg: &Config,
    accounts: Arc<dyn AccountStore>,
    planes: Arc<dyn DataPlaneStore>,
    uow: Arc<dyn UnitOfWorkFactory>,
) -> anyhow::Result<Storage> {
    let (direct, hybrid) = match &cfg.storage {
        StorageConfig::Direct { s3, sts } => {
            let direct = StoragePath {
                vendor: Arc::new(StsVendor::new(sts.clone(), s3.clone())?),
                metadata: Arc::new(S3MetadataStore::new(object_store(s3).await?)),
            };
            (Some(direct), saas_hybrid_path(cfg, planes)?)
        }
        StorageConfig::Hybrid { grant_signing_key } => {
            tracing::info!("hybrid: no storage credential; grants are signed, metadata is relayed");
            let hybrid = hybrid_path(grant_signing_key, cfg.cred_ttl_secs, planes)?;
            (None, Some(hybrid))
        }
    };
    let (hybrid, relay) = match hybrid {
        Some((path, relay)) => (Some(path), Some(relay)),
        None => (None, None),
    };
    let router = Arc::new(StorageRouter::new(accounts, uow, direct, hybrid));
    Ok(Storage {
        vendor: router.clone(),
        metadata: router,
        relay,
    })
}

/// A byoc deployment pulls its record now and every LAKE_PLATFORM_PULL_SECS
/// and reports its health (outbound only).
fn spawn_platform_pull(services: Arc<Services>, link: &PlatformLinkConfig) -> anyhow::Result<()> {
    let client = HttpPlatformLink::new(&link.url, link.account_id, &link.token_file)?;
    let every = Duration::from_secs(link.pull_secs);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(every);
        loop {
            ticker.tick().await;
            if let Err(e) = services.deployment.pull_once(&client).await {
                tracing::warn!(error = %e, "pulling the account record from the platform failed");
            }
        }
    });
    Ok(())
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

/// Every second, move computes along (start, auto-stop, disabled add-ons)
/// and, once a minute, sample their health.
fn spawn_compute_tick(services: Arc<Services>, every: Duration) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(every);
        loop {
            ticker.tick().await;
            match services.compute.tick().await {
                Ok(r) if r.transitions > 0 => {
                    tracing::info!(transitions = r.transitions, "compute tick");
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "compute tick failed"),
            }
        }
    });
}

/// Every 10 minutes, queue the daily backups of database instances that
/// are due, and delete the expired ones (phase 8).
fn spawn_backups(services: Arc<Services>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(600));
        loop {
            ticker.tick().await;
            match services.oltp.schedule_backups().await {
                Ok(n) if n > 0 => tracing::info!(queued = n, "database backups"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "database backups failed"),
            }
            match services.oltp.expire_backups().await {
                Ok((0, 0)) => {}
                Ok((queued, dropped)) => {
                    tracing::info!(queued, dropped, "expired database backups");
                }
                Err(e) => tracing::warn!(error = %e, "expired database backups failed"),
            }
        }
    });
}

/// Every LAKE_WORKFLOW_TICK_SECS, or as soon as a task job ends or a run
/// changes, fire due workflow triggers and advance active runs (0: off).
fn spawn_workflow_tick(services: Arc<Services>, every_secs: u64) {
    if every_secs == 0 {
        return;
    }
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(every_secs));
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                () = services.workflows.woken() => {}
            }
            match services.workflows.tick().await {
                Ok(r) if r.fired + r.advanced > 0 => {
                    tracing::debug!(fired = r.fired, advanced = r.advanced, "workflow tick");
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "workflow tick failed"),
            }
        }
    });
}

/// On the workflow tick's interval, fire due quality monitor slots and
/// settle active refreshes from their jobs (phase 17; 0: off).
fn spawn_quality_tick(services: Arc<Services>, every_secs: u64) {
    if every_secs == 0 {
        return;
    }
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(every_secs));
        loop {
            ticker.tick().await;
            match services.quality.tick().await {
                Ok(r) if r.fired + r.settled > 0 => {
                    tracing::debug!(fired = r.fired, settled = r.settled, "quality tick");
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "quality tick failed"),
            }
        }
    });
}

/// Every LAKE_SYSTEM_EXPORT_INTERVAL_SECS, queue the system-table exports
/// that are due (0: off). The audit retention runs hourly either way.
fn spawn_system_tables(services: Arc<Services>, interval_secs: u64) {
    let exports = services.clone();
    if interval_secs > 0 {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
            loop {
                ticker.tick().await;
                match exports.system.export_tick().await {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(queued = n, "system-table exports queued"),
                    Err(e) => tracing::warn!(error = %e, "system-table export run failed"),
                }
            }
        });
    } else {
        tracing::info!("system-table export disabled (LAKE_SYSTEM_EXPORT_INTERVAL_SECS=0)");
    }
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(3600));
        loop {
            ticker.tick().await;
            match services.system.purge().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(deleted = n, "audit retention"),
                Err(e) => tracing::warn!(error = %e, "audit retention failed"),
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
        data_planes: services.data_planes.clone(),
    };
    let bound = grpc::spawn(agent.listen, tls, stream, Duration::from_secs(1)).await?;
    tracing::info!(listen = %bound, "agent stream server ready");
    Ok(())
}

/// Idempotent startup: the bootstrap account with its metastore, default
/// workspace and system catalog, the managed plane, tuple subjects.
async fn bootstrap(
    cfg: &Config,
    services: &Services,
    pool: &sqlx::PgPool,
    fga: &OpenFga,
) -> anyhow::Result<lake_metastore::domain::Account> {
    let seed = BootstrapAccount {
        name: cfg.tenancy.account_name.clone(),
        admins: Admins {
            account: cfg.account_admins.clone(),
            metastore: cfg.metastore_admins.clone(),
        },
        // Earlier phases kept every tuple in the bootstrap store; a byoc
        // deployment makes its account's own.
        store: (cfg.mode != DeploymentMode::Byoc).then(|| fga.store_id().to_string()),
        managed_agents: cfg.tenancy.managed_agents.clone(),
    };
    let account = services
        .tenancy
        .ensure_bootstrap(&seed)
        .await
        .context("bootstrapping the bootstrap account")?;
    postgres::backfill_subjects(pool)
        .await
        .context("backfilling tuple subjects")?;
    Ok(account)
}

/// The scheduler's periodic loops: lease sweep, system tables, compute
/// and workflows.
fn spawn_scheduler_loops(services: &Arc<Services>, cfg: &Config) {
    let sweep_every = u64::try_from(cfg.scheduler.lease_secs / 3)
        .unwrap_or(1)
        .max(1);
    spawn_sweeper(services.clone(), Duration::from_secs(sweep_every));
    spawn_system_tables(services.clone(), cfg.scheduler.system_export_interval_secs);
    spawn_compute_tick(services.clone(), Duration::from_secs(1));
    spawn_workflow_tick(services.clone(), cfg.scheduler.workflow_tick_secs);
    spawn_quality_tick(services.clone(), cfg.scheduler.workflow_tick_secs);
    spawn_backups(services.clone());
    spawn_vector_follow(services.clone(), cfg.scheduler.vector_follow_secs);
    spawn_platform_ops(services.clone(), cfg.tenancy.ops_tick_secs);
    if services.platform.serves_platform() {
        let ops = services.ops.billing.clone();
        billing_config::spawn(ops, cfg.tenancy.ops_tick_secs, cfg.dev_auth);
    }
}

/// Every LAKE_PLATFORM_OPS_SECS on the platform plane: usage rollup, agent
/// status snapshot, closures past their export window (phase 11; 0: off).
fn spawn_platform_ops(services: Arc<Services>, every_secs: u64) {
    if every_secs == 0 || !services.platform.serves_platform() {
        return;
    }
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(every_secs));
        loop {
            ticker.tick().await;
            let done = services.ops.tick().await;
            match done.rollup {
                Ok(0) => {}
                Ok(n) => tracing::info!(records = n, "usage rollup"),
                Err(e) => tracing::warn!(error = %e, "usage rollup failed"),
            }
            if let Err(e) = done.snapshot {
                tracing::warn!(error = %e, "agent status snapshot failed");
            }
            match done.deleted {
                Ok(0) => {}
                Ok(n) => tracing::info!(accounts = n, "closed accounts purged and deleted"),
                Err(e) => tracing::warn!(error = %e, "closure pass failed"),
            }
        }
    });
}

/// Every LAKE_VECTOR_FOLLOW_SECS, queue syncs of continuous vector indexes
/// whose source moved to a new snapshot (0: off).
fn spawn_vector_follow(services: Arc<Services>, every_secs: u64) {
    if every_secs == 0 {
        return;
    }
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(every_secs));
        loop {
            ticker.tick().await;
            match services.ai.follow_sources().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(queued = n, "continuous vector index syncs"),
                Err(e) => tracing::warn!(error = %e, "continuous vector index pass failed"),
            }
        }
    });
}

fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
}

fn hmac_tokens(cfg: &Config) -> HmacTokens {
    HmacTokens::new(
        cfg.scheduler.token_key.as_deref(),
        cfg.scheduler.data_token_key.as_deref(),
    )
}

/// The system tables' store and the platform plane's records (phase 11):
/// schema `platform` as lake_platform (its own pool); the tenant sources
/// and data planes as lake_scheduler.
async fn platform_stores(
    cfg: &Config,
    platform: sqlx::PgPool,
    scheduler: sqlx::PgPool,
) -> anyhow::Result<(Arc<PgSystemTables>, PlatformPorts)> {
    let purge = purge_ports(cfg, platform.clone()).await?;
    let system = Arc::new(PgSystemTables::new(scheduler.clone(), platform.clone()));
    let billing = billing_config::billing_ports(
        Arc::new(postgres::PgBillingStore::new(platform.clone())),
        &billing_config::process_env,
        cfg.dev_auth,
    )?;
    let ports = PlatformPorts {
        usage: Arc::new(postgres::PgUsageLedger::new(
            scheduler.clone(),
            platform.clone(),
        )),
        staff: Arc::new(postgres::PgStaffRecords::new(platform.clone())),
        fleet: Arc::new(postgres::PgFleetRecords::new(platform, scheduler)),
        purge,
        billing,
    };
    Ok((system, ports))
}

/// The account purge's adapters (ADR-039), when a lake_purger login is set.
async fn purge_ports(
    cfg: &Config,
    platform: sqlx::PgPool,
) -> anyhow::Result<Option<lake_metastore::application::platform::purge::PurgePorts>> {
    let s3 = match &cfg.storage {
        StorageConfig::Direct { s3, .. } => Some(s3),
        StorageConfig::Hybrid { .. } => None,
    };
    purge_wiring::purge_ports(PurgeWiring {
        openfga_url: &cfg.openfga_url,
        s3,
        platform,
    })
    .await
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    // `lake-metastore migrate`: migrations as a separate step (ADR-036).
    if std::env::args().nth(1).as_deref() == Some("migrate") {
        let url = postgres::migrate_url_from_env().context("set LAKE_MIGRATE_DATABASE_URL")?;
        return postgres::migrate(&url).await;
    }
    run(Config::from_env()?).await
}

/// The metastore process, until it ends.
async fn run(cfg: Config) -> anyhow::Result<()> {
    let pools = postgres::open(&cfg.database).await?;
    let (pool, scheduler_pool) = (pools.app, pools.scheduler);
    let fga = Arc::new(connect_fga(&cfg, &pool).await?);
    let accounts: Arc<dyn AccountStore> =
        Arc::new(PgAccounts::new(pool.clone(), scheduler_pool.clone()));
    let planes: Arc<dyn DataPlaneStore> =
        Arc::new(PgDataPlanes::new(pool.clone(), scheduler_pool.clone()));
    let uow: Arc<dyn UnitOfWorkFactory> = Arc::new(PgUnitOfWorkFactory::new(pool.clone()));
    let storage = storage(&cfg, accounts.clone(), planes.clone(), uow.clone()).await?;
    let relay = Arc::new(PgOutboxRelay::new(pool.clone(), fga.clone()));
    let tokens = Arc::new(hmac_tokens(&cfg));

    let (system, platform) = platform_stores(&cfg, pools.platform, scheduler_pool.clone()).await?;
    let registry = Arc::new(AgentRegistry::new());
    let services = Arc::new(Services::new(Deps {
        uow,
        relay: relay.clone(),
        authorizer: fga.clone(),
        vendor: storage.vendor,
        metadata: storage.metadata,
        queue: Arc::new(PgJobQueue::new(scheduler_pool.clone())),
        tokens: tokens.clone(),
        clock: Arc::new(SystemClock),
        ids: Arc::new(RandomIds),
        agents: registry.clone(),
        audit: Arc::new(PgAuditLog::new(pool.clone())),
        compute: Arc::new(PgComputeFleet::new(scheduler_pool.clone())),
        oltp_fleet: Arc::new(PgOltpFleet::new(scheduler_pool.clone())),
        workflow_schedule: Arc::new(PgWorkflowSchedule::new(scheduler_pool.clone())),
        quality_schedule: Arc::new(PgQualitySchedule::new(scheduler_pool.clone())),
        ai_fleet: Arc::new(postgres::PgAiFleet::new(scheduler_pool.clone())),
        secret_tombstones: Arc::new(postgres::PgSecretTombstones::new(scheduler_pool.clone())),
        foreign_sync: Arc::new(postgres::PgForeignSyncQueue::new(scheduler_pool.clone())),
        zones: Arc::new(SystemTimeZones),
        auth: sign_in_ports(&cfg, &scheduler_pool)?,
        system,
        platform,
        tenancy: TenancyPorts {
            accounts,
            planes,
            stores: fga.clone(),
        },
        settings: settings(&cfg),
    }));
    let account = bootstrap(&cfg, &services, &pool, &fga).await?;
    if let Some(link) = &cfg.tenancy.platform {
        spawn_platform_pull(services.clone(), link)?;
    }
    relay.spawn_background(Duration::from_secs(2));
    spawn_scheduler_loops(&services, &cfg);
    start_agent_server(&cfg, &services, storage.relay, registry).await?;
    let state = AppState {
        services,
        dev_auth: cfg.dev_auth,
        tokens,
    };
    serve(&cfg, state, &account).await
}

async fn connect_fga(cfg: &Config, pool: &sqlx::PgPool) -> anyhow::Result<OpenFga> {
    OpenFga::connect(&cfg.openfga_url, pool)
        .await
        .context("OpenFGA bootstrap")
}

/// Sign-in (ADR-016): platform token keys, the identity provider's admin
/// API and the account picker's email index (as lake_scheduler).
fn sign_in_ports(
    cfg: &Config,
    scheduler: &sqlx::PgPool,
) -> anyhow::Result<lake_metastore::application::signin::AuthPorts> {
    let index = Arc::new(postgres::PgSignInIndex::new(scheduler.clone()));
    identity_provider::auth_ports(&cfg.auth, Arc::new(SystemClock), index)
}

/// The HTTP API, until the process ends.
async fn serve(
    cfg: &Config,
    state: AppState,
    account: &lake_metastore::domain::Account,
) -> anyhow::Result<()> {
    let app = router(state)?;
    let listener = tokio::net::TcpListener::bind(cfg.listen).await?;
    tracing::info!(listen = %cfg.listen, mode = ?cfg.mode, account = %account.name, fga_store = account.fga_store.as_deref().unwrap_or(""), "metastore ready");
    // The peer address is the audit event's source (P-AUDIT-01); forwarded
    // headers are never read.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}
