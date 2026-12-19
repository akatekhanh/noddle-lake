//! Postgres adapter: repositories and the Unit of Work over one sqlx
//! transaction, plus the outbox relay (ADR-015).
//!
//! Every transaction runs as role lake_app with lake.account_id and
//! lake.workspace_id set locally, so forced row-level security scopes every
//! statement to the tenant (P-TENANT-01). How the pools log in and when
//! migrations run: `logins` and `migrate` (ADR-036 default).

mod account_admins;
mod accounts;
mod ai;
mod ai_fleet;
mod ai_functions;
mod ai_rows;
mod audit;
mod backfill;
mod billing_accounts;
mod billing_invoices;
mod billing_ledger;
mod billing_list_prices;
mod billing_store;
mod catalogs;
mod cleanups;
mod computes;
mod dashboards;
mod data_planes;
mod evaluations;
mod fleet;
mod foreign;
mod grants;
mod groups;
mod identity;
mod insights;
mod jobs;
mod logins;
mod marts;
mod metastores;
mod metric_views;
mod migrate;
mod objects;
mod oltp;
mod oltp_daily;
mod online_tables;
mod outbox;
mod outbox_retry;
mod platform_fleet;
mod platform_records;
mod platform_sources;
mod platform_usage;
mod policies;
mod purge;
mod purge_journal;
mod purge_records;
mod qa_spaces;
mod quality;
mod queue;
mod search;
mod secret_tombstones;
mod sign_in;
mod system;
mod system_prices;
mod system_usage;
mod tables;
mod workflow_runs;
mod workflow_schedule;
mod workflows;
mod workspaces;
mod wsobjects;

pub use backfill::backfill_subjects;
pub use logins::{DatabaseConfig, Logins, Pools, migrate_url_from_env, open};
pub use migrate::migrate;

use anyhow::Context;
use async_trait::async_trait;
use sqlx::postgres::PgConnectOptions;
use sqlx::{PgPool, Postgres, Transaction};

pub use accounts::PgAccounts;
pub use ai_fleet::PgAiFleet;
pub use audit::PgAuditLog;
pub use billing_store::PgBillingStore;
pub use data_planes::PgDataPlanes;
pub use fleet::PgComputeFleet;
pub use foreign::PgForeignSyncQueue;
pub use oltp_daily::PgOltpFleet;
pub use outbox::PgOutboxRelay;
pub use platform_fleet::PgFleetRecords;
pub use platform_records::PgStaffRecords;
pub use platform_usage::PgUsageLedger;
pub use purge::{PgTenantRecords, open_purger};
pub use purge_journal::PgPurgeJournal;
pub use quality::PgQualitySchedule;
pub use queue::PgJobQueue;
pub use secret_tombstones::PgSecretTombstones;
pub use sign_in::PgSignInIndex;
pub use system::PgSystemTables;
pub use workflow_schedule::PgWorkflowSchedule;

use lake_catalog::ports::{
    CatalogRepository, CatalogUnitOfWork, GrantRepository, PolicyRepository, TableRepository,
};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;
use lake_kernel::ports::{GroupDirectory, PrincipalRepository, TupleOutbox, WorkspaceDirectory};

use crate::ports::{
    GroupRepository, JobRepository, MartRepository, MetastoreRepository, OltpRepository,
    UnitOfWork, UnitOfWorkFactory, WorkspaceRepository,
};

/// Fallback helpers on a superuser URL (tests; the metastore itself uses
/// `open`). Apply pending migrations, then open a pool whose sessions run
/// as lake_app.
pub async fn connect(database_url: &str) -> anyhow::Result<PgPool> {
    migrate(database_url).await?;
    let opts: PgConnectOptions = database_url.parse().context("LAKE_DATABASE_URL")?;
    logins::set_role_pool(opts, "SET ROLE lake_app", 16).await
}

/// A pool for the scheduler (lake_scheduler, migration 0002) on a superuser
/// URL. Call after `connect`.
pub async fn connect_scheduler(database_url: &str) -> anyhow::Result<PgPool> {
    let opts: PgConnectOptions = database_url.parse().context("LAKE_DATABASE_URL")?;
    logins::set_role_pool(opts, "SET ROLE lake_scheduler", 4).await
}

/// A pool for the platform plane's own records (role lake_platform,
/// migration 0026: schema `platform`, which the tenant roles cannot reach)
/// on a superuser URL. Call after `connect`.
pub async fn connect_platform(database_url: &str) -> anyhow::Result<PgPool> {
    let opts: PgConnectOptions = database_url.parse().context("LAKE_DATABASE_URL")?;
    logins::set_role_pool(opts, "SET ROLE lake_platform", 4).await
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
impl lake_kernel::ports::UnitOfWork for PgUnitOfWork {
    fn outbox(&mut self) -> &mut dyn TupleOutbox {
        self
    }
    fn directory(&mut self) -> &mut dyn GroupDirectory {
        self
    }
    fn principals(&mut self) -> &mut dyn PrincipalRepository {
        self
    }
    fn tenancy(&mut self) -> &mut dyn WorkspaceDirectory {
        self
    }
    async fn commit(self: Box<Self>) -> AppResult<()> {
        self.tx.commit().await.map_err(db_err)
    }
}

impl CatalogUnitOfWork for PgUnitOfWork {
    fn catalogs(&mut self) -> &mut dyn CatalogRepository {
        self
    }
    fn tables(&mut self) -> &mut dyn TableRepository {
        self
    }
    fn grants(&mut self) -> &mut dyn GrantRepository {
        self
    }
    fn policies(&mut self) -> &mut dyn PolicyRepository {
        self
    }
    fn objects(&mut self) -> &mut dyn lake_catalog::ports::ObjectRepository {
        self
    }
    fn foreign(&mut self) -> &mut dyn lake_catalog::ports::ForeignRepository {
        self
    }
    fn metric_views(&mut self) -> &mut dyn lake_catalog::ports::MetricViewRepository {
        self
    }
}

impl UnitOfWork for PgUnitOfWork {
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
    fn oltp(&mut self) -> &mut dyn OltpRepository {
        self
    }
    fn computes(&mut self) -> &mut dyn crate::ports::ComputeRepository {
        self
    }
    fn metastores(&mut self) -> &mut dyn MetastoreRepository {
        self
    }
    fn workflows(&mut self) -> &mut dyn crate::ports::WorkflowRepository {
        self
    }
    fn query_history(&mut self) -> &mut dyn crate::ports::QueryHistoryRepository {
        self
    }
    fn oltp_daily(&mut self) -> &mut dyn crate::ports::OltpDailyRepository {
        self
    }
    fn identity(&mut self) -> &mut dyn crate::ports::IdentityRepository {
        self
    }
    fn workspace_objects(&mut self) -> &mut dyn crate::ports::WorkspaceObjectRepository {
        self
    }
    fn ai(&mut self) -> &mut dyn crate::ports::AiRepository {
        self
    }
    fn ai_functions(&mut self) -> &mut dyn crate::ports::AiFunctionRepository {
        self
    }
    fn dashboards(&mut self) -> &mut dyn crate::ports::DashboardRepository {
        self
    }
    fn qa_spaces(&mut self) -> &mut dyn crate::ports::QaSpaceRepository {
        self
    }
    fn quality_monitors(&mut self) -> &mut dyn crate::ports::QualityMonitorRepository {
        self
    }
    fn evaluations(&mut self) -> &mut dyn crate::ports::EvaluationRepository {
        self
    }
    fn account_admins(&mut self) -> &mut dyn crate::ports::AccountAdminRepository {
        self
    }
    fn sign_in(&mut self) -> &mut dyn crate::ports::SignInRepository {
        self
    }
    fn search(&mut self) -> &mut dyn crate::ports::SearchRepository {
        self
    }
}
