//! PurgeJournal over platform.account_purges (migration account_purge), as
//! lake_platform: one row per purged account, its step, report and lease.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::domain::platform_ops::purge::{PurgeOrigin, PurgeReport, PurgeRun, PurgeStep};
use crate::ports::purge::PurgeJournal;
use lake_kernel::application::{AppError, AppResult};

pub struct PgPurgeJournal {
    pool: PgPool,
}

impl PgPurgeJournal {
    /// `pool` must run as lake_platform.
    pub fn new(pool: PgPool) -> Self {
        PgPurgeJournal { pool }
    }
}

const COLS: &str = "account_id, account_name, mode, origin, step, started_at, updated_at, \
     finished_at, last_error, report";

#[derive(sqlx::FromRow)]
struct Row {
    account_id: Uuid,
    account_name: String,
    mode: String,
    origin: String,
    step: String,
    started_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    report: Value,
}

fn corrupt(e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("stored purge run is invalid: {e}"))
}

impl TryFrom<Row> for PurgeRun {
    type Error = AppError;

    fn try_from(r: Row) -> AppResult<Self> {
        Ok(PurgeRun {
            account_id: r.account_id,
            account_name: r.account_name,
            mode: r.mode,
            origin: PurgeOrigin::parse(&r.origin).map_err(corrupt)?,
            step: PurgeStep::parse(&r.step).map_err(corrupt)?,
            started_at: r.started_at,
            updated_at: r.updated_at,
            finished_at: r.finished_at,
            last_error: r.last_error,
            report: serde_json::from_value::<PurgeReport>(r.report).map_err(corrupt)?,
        })
    }
}

#[async_trait]
impl PurgeJournal for PgPurgeJournal {
    async fn run(&self, account: Uuid) -> AppResult<Option<PurgeRun>> {
        let row: Option<Row> = sqlx::query_as(&format!(
            "SELECT {COLS} FROM platform.account_purges WHERE account_id = $1"
        ))
        .bind(account)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(PurgeRun::try_from).transpose()
    }

    async fn save(&self, run: &PurgeRun) -> AppResult<()> {
        let report = serde_json::to_value(&run.report).map_err(corrupt)?;
        sqlx::query(&format!(
            "INSERT INTO platform.account_purges ({COLS}) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (account_id) DO UPDATE SET step = excluded.step, \
             updated_at = excluded.updated_at, finished_at = excluded.finished_at, \
             last_error = excluded.last_error, report = excluded.report"
        ))
        .bind(run.account_id)
        .bind(&run.account_name)
        .bind(&run.mode)
        .bind(run.origin.as_str())
        .bind(run.step.as_str())
        .bind(run.started_at)
        .bind(run.updated_at)
        .bind(run.finished_at)
        .bind(run.last_error.as_deref())
        .bind(report)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn claim(&self, account: Uuid, holder: Uuid, until: DateTime<Utc>) -> AppResult<bool> {
        let done = sqlx::query(
            "UPDATE platform.account_purges SET lease_holder = $2, lease_until = $3 \
             WHERE account_id = $1 \
               AND (lease_holder IS NULL OR lease_holder = $2 OR lease_until < now())",
        )
        .bind(account)
        .bind(holder)
        .bind(until)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn release(&self, account: Uuid, holder: Uuid) -> AppResult<()> {
        sqlx::query(
            "UPDATE platform.account_purges SET lease_holder = NULL, lease_until = NULL \
             WHERE account_id = $1 AND lease_holder = $2",
        )
        .bind(account)
        .bind(holder)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
