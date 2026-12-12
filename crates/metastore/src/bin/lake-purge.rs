//! lake-purge: purge dev and test fixture accounts (ADR-039) through the
//! metastore's own purge path, for dev/purge-accounts.sh.
//!
//!   lake-purge --account <uuid> [--account <uuid> ...]
//!
//! Runs with the main metastore's environment (dev/lib/procs.sh
//! metastore_env) and refuses unless LAKE_DEV_AUTH=1. Only accounts whose
//! name is a fixture name (domain purge::is_dev_fixture) are purged, never
//! the bootstrap account or dev, acme, qa-tenant. It does not migrate: the
//! schema must already carry migration 0033 (the metastore applies it).
//! It cannot queue OLTP drop jobs, so an account with database instances
//! is refused (delete them first). Prints each run's report as JSON: names
//! and counts only, never a setting value.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use lake_kernel::ports::system::{RandomIds, SystemClock};
use lake_metastore::adapters::postgres::PgStaffRecords;
use lake_metastore::adapters::purge_wiring::{PurgeWiring, purge_ports};
use lake_metastore::application::platform::purge::{PurgeDeps, PurgeService, PurgeSettings};
use lake_metastore::config::{Config, StorageConfig};
use lake_metastore::domain::tenancy::bootstrap_account_id;

fn accounts() -> Result<Vec<Uuid>> {
    let mut args = std::env::args().skip(1);
    let mut ids = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--account" => {
                let v = args.next().context("--account needs a uuid")?;
                ids.push(Uuid::parse_str(&v).context("--account needs a uuid")?);
            }
            "-h" | "--help" => {
                println!("lake-purge --account <uuid> [--account <uuid> ...]");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other}"),
        }
    }
    if ids.is_empty() {
        bail!("no --account given");
    }
    Ok(ids)
}

/// lake_platform: its login, else the superuser fallback with SET ROLE.
async fn platform_pool(cfg: &Config) -> Result<PgPool> {
    let url = match (&cfg.database.logins, &cfg.database.superuser) {
        (Some(logins), _) => logins.platform.clone(),
        (None, Some(url)) => url.clone(),
        (None, None) => bail!("no database login"),
    };
    let superuser = cfg.database.logins.is_none();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(move |conn, _| {
            Box::pin(async move {
                if superuser {
                    sqlx::Executor::execute(conn, "SET ROLE lake_platform").await?;
                }
                Ok(())
            })
        })
        .connect(&url)
        .await
        .context("connecting as lake_platform")?;
    let ready: bool =
        sqlx::query_scalar("SELECT to_regclass('platform.account_purges') IS NOT NULL")
            .fetch_one(&pool)
            .await?;
    if !ready {
        bail!("migration 0033 (account purge) is not applied: start the metastore once to migrate");
    }
    Ok(pool)
}

async fn service(cfg: &Config) -> Result<PurgeService> {
    let platform = platform_pool(cfg).await?;
    let (s3, bucket) = match &cfg.storage {
        StorageConfig::Direct { s3, .. } => (Some(s3), s3.bucket.clone()),
        StorageConfig::Hybrid { .. } => (None, String::new()),
    };
    let ports = purge_ports(PurgeWiring {
        openfga_url: &cfg.openfga_url,
        s3,
        platform: platform.clone(),
    })
    .await?
    .context("no lake_purger login: run dev/db-roles.sh, then set LAKE_DATABASE_URL_PURGER")?;
    let bootstrap = match &cfg.tenancy.platform {
        Some(link) => link.account_id,
        None => bootstrap_account_id(&cfg.tenancy.account_name),
    };
    Ok(PurgeService::new(PurgeDeps {
        ports,
        staff: Arc::new(PgStaffRecords::new(platform)),
        oltp: None,
        clock: Arc::new(SystemClock),
        ids: Arc::new(RandomIds),
        settings: PurgeSettings {
            bucket,
            bootstrap_account: bootstrap,
            dev_auth: cfg.dev_auth,
            data_plane_wait_days: 7,
        },
    }))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let ids = accounts()?;
    let cfg = Config::from_env()?;
    if !cfg.dev_auth {
        bail!("lake-purge runs only with LAKE_DEV_AUTH=1 (dev fixture accounts)");
    }
    let purge = service(&cfg).await?;
    let mut failed = 0;
    for id in ids {
        match purge.purge_fixture(id).await {
            Ok(run) => println!("{}", serde_json::to_string(&run)?),
            Err(e) => {
                failed += 1;
                eprintln!("account {id}: {e}");
            }
        }
    }
    if failed > 0 {
        bail!("{failed} account(s) not purged");
    }
    Ok(())
}
