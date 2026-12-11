//! Postgres adapter: repositories and the Unit of Work over one sqlx
//! transaction, plus the outbox relay (ADR-015).
//!
//! Every transaction runs as role lake_app with lake.account_id and
//! lake.workspace_id set locally, so forced row-level security scopes every
//! statement to the tenant (P-TENANT-01).

mod backfill;
mod catalogs;
mod cleanups;
mod grants;
mod groups;
mod jobs;
mod marts;
mod oltp;
mod outbox;
mod policies;
mod queue;
mod tables;
mod workspaces;

pub use backfill::backfill_subjects;

use std::time::Duration;

use anyhow::Context;
use async_trait::async_trait;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, Executor, PgConnection, PgPool, Postgres, Transaction};

pub use outbox::PgOutboxRelay;
pub use queue::PgJobQueue;

use crate::application::{AppError, AppResult};
use crate::domain::Tenant;
use crate::ports::{
    CatalogRepository, GrantRepository, GroupRepository, JobRepository, MartRepository,
    OltpRepository, PolicyRepository, PrincipalRepository, TableRepository, TupleOutbox,
    UnitOfWork, UnitOfWorkFactory, WorkspaceRepository,
};

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Apply pending migrations (versioned; never a fresh database), then open a
/// pool whose sessions run as lake_app.
pub async fn connect(database_url: &str) -> anyhow::Result<PgPool> {
    let opts: PgConnectOptions = database_url.parse().context("LAKE_DATABASE_URL")?;
    let mut admin = PgConnection::connect_with(&opts)
        .await
        .context("connecting to the metastore database")?;
    MIGRATOR
        .run(&mut admin)
        .await
        .context("running migrations")?;
    admin.close().await?;
    pool_as(opts, "SET ROLE lake_app", 16).await
}

/// A pool for the scheduler (lake_scheduler, migration 0002). Call after `connect`.
pub async fn connect_scheduler(database_url: &str) -> anyhow::Result<PgPool> {
    let opts: PgConnectOptions = database_url.parse().context("LAKE_DATABASE_URL")?;
    pool_as(opts, "SET ROLE lake_scheduler", 4).await
}

async fn pool_as(
    opts: PgConnectOptions,
    set_role: &'static str,
    size: u32,
) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(size)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(move |conn, _| {
            Box::pin(async move {
                conn.execute(set_role).await?;
                Ok(())
            })
        })
        .connect_with(opts)
        .await?;
    Ok(pool)
}

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    if let sqlx::Error::Database(db) = &e
        && db.is_unique_violation()
    {
        return AppError::AlreadyExists(
            "ALREADY_EXISTS: an object with that name already exists in the parent".into(),
        );
    }
    AppError::Internal(e.into())
}

pub struct PgUnitOfWorkFactory {
    pool: PgPool,
}

impl PgUnitOfWorkFactory {
    pub fn new(pool: PgPool) -> Self {
        PgUnitOfWorkFactory { pool }
    }
}

/// Start a transaction bound to a tenant.
pub(crate) async fn tenant_tx(
    pool: &PgPool,
    tenant: Tenant,
) -> AppResult<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await.map_err(db_err)?;
    sqlx::query(
        "SELECT set_config('lake.account_id', $1, true), set_config('lake.workspace_id', $2, true)",
    )
    .bind(tenant.account_id.to_string())
    .bind(tenant.workspace_id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    Ok(tx)
}

#[async_trait]
impl UnitOfWorkFactory for PgUnitOfWorkFactory {
    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn UnitOfWork>> {
        let tx = tenant_tx(&self.pool, tenant).await?;
        Ok(Box::new(PgUnitOfWork { tx, tenant }))
    }
}

/// One tenant-scoped transaction. Implements every repository port, so rows
/// and outbox entries written through it commit atomically.
pub struct PgUnitOfWork {
    tx: Transaction<'static, Postgres>,
    tenant: Tenant,
}

#[async_trait]
impl UnitOfWork for PgUnitOfWork {
    fn catalogs(&mut self) -> &mut dyn CatalogRepository {
        self
    }
    fn tables(&mut self) -> &mut dyn TableRepository {
        self
    }
    fn grants(&mut self) -> &mut dyn GrantRepository {
        self
    }
    fn jobs(&mut self) -> &mut dyn JobRepository {
        self
    }
    fn workspaces(&mut self) -> &mut dyn WorkspaceRepository {
        self
    }
    fn groups(&mut self) -> &mut dyn GroupRepository {
        self
    }
    fn marts(&mut self) -> &mut dyn MartRepository {
        self
    }
    fn policies(&mut self) -> &mut dyn PolicyRepository {
        self
    }
    fn principals(&mut self) -> &mut dyn PrincipalRepository {
        self
    }
    fn oltp(&mut self) -> &mut dyn OltpRepository {
        self
    }
    fn outbox(&mut self) -> &mut dyn TupleOutbox {
        self
    }
    async fn commit(self: Box<Self>) -> AppResult<()> {
        self.tx.commit().await.map_err(db_err)
    }
}
