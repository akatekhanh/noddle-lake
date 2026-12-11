//! Composition root: load config, build adapters, wire them into services,
//! start the server. No logic lives here.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use lake_metastore::adapters::http::{AppState, router};
use lake_metastore::adapters::openfga::OpenFga;
use lake_metastore::adapters::postgres::{self, PgOutboxRelay, PgUnitOfWorkFactory};
use lake_metastore::adapters::s3::{S3Client, S3Credentials, S3MetadataStore};
use lake_metastore::adapters::sts::StsVendor;
use lake_metastore::application::{Deps, Services, Settings};
use lake_metastore::config::Config;
use lake_metastore::domain::Tenant;
use lake_metastore::ports::system::{RandomIds, SystemClock};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cfg = Config::from_env()?;

    let pool = postgres::connect(&cfg.database_url).await?;
    let fga = Arc::new(
        OpenFga::connect(&cfg.openfga_url, &pool)
            .await
            .context("OpenFGA bootstrap")?,
    );
    let s3 = S3Client::new(
        &cfg.s3.endpoint,
        &cfg.s3.region,
        S3Credentials {
            access_key: cfg.s3.access_key.clone(),
            secret_key: cfg.s3.secret_key.clone(),
            session_token: None,
        },
    )?;
    s3.ensure_bucket(&cfg.s3.bucket)
        .await
        .context("object storage bootstrap")?;
    let relay = Arc::new(PgOutboxRelay::new(pool.clone(), fga.clone()));

    let services = Arc::new(Services::new(Deps {
        uow: Arc::new(PgUnitOfWorkFactory::new(pool.clone())),
        relay: relay.clone(),
        authorizer: fga.clone(),
        vendor: Arc::new(StsVendor::new(cfg.sts.clone(), cfg.s3.clone())?),
        metadata: Arc::new(S3MetadataStore::new(s3)),
        clock: Arc::new(SystemClock),
        ids: Arc::new(RandomIds),
        settings: Settings {
            bucket: cfg.s3.bucket.clone(),
            list_scan_budget: cfg.list_scan_budget,
            fresh_window_secs: 10,
        },
    }));
    let ms = services
        .bootstrap
        .ensure_metastore(Tenant::dev(), "dev", &cfg.metastore_admins)
        .await?;
    relay.spawn_background(Duration::from_secs(2));

    let app = router(AppState {
        services,
        dev_auth: cfg.dev_auth,
    });
    let listener = tokio::net::TcpListener::bind(cfg.listen).await?;
    tracing::info!(listen = %cfg.listen, metastore = %ms.id, fga_store = fga.store_id(), "metastore ready");
    axum::serve(listener, app).await?;
    Ok(())
}
