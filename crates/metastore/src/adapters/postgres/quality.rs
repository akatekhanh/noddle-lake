//! QualityMonitorRepository (migration 0044; RLS scopes every statement to
//! the tenant's account) and the scheduler's cross-tenant QualitySchedule
//! over the lake_scheduler pool.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::quality::{MonitorRefresh, RefreshState, RefreshTrigger, StoredMonitor};
use crate::ports::{MonitorItem, QualityMonitorRepository, QualitySchedule};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

const MONITOR_COLS: &str = "table_id, workspace_id, owner, definition, output_schema_id, \
     profile_table_id, drift_table_id, next_refresh_at, created_at, created_by, updated_at, updated_by";
const REFRESH_COLS: &str = "id, workspace_id, table_id, trigger, state, profile_job, drift_job, \
     error, created_at, created_by, finished_at";

fn corrupt(e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("stored quality monitor row is invalid: {e}"))
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[derive(sqlx::FromRow)]
struct MonitorRow {
    table_id: Uuid,
    workspace_id: Uuid,
    owner: String,
    definition: Value,
    output_schema_id: Uuid,
    profile_table_id: Option<Uuid>,
    drift_table_id: Option<Uuid>,
    next_refresh_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<String>,
}

impl MonitorRow {
    fn into_domain(self) -> AppResult<StoredMonitor> {
        Ok(StoredMonitor {
            table_id: self.table_id,
            workspace_id: self.workspace_id,
            owner: self.owner,
            definition: serde_json::from_value(self.definition).map_err(corrupt)?,
            output_schema_id: self.output_schema_id,
            profile_table_id: self.profile_table_id,
            drift_table_id: self.drift_table_id,
            next_refresh_at: self.next_refresh_at,
            created_at: self.created_at,
            created_by: self.created_by,
            updated_at: self.updated_at,
            updated_by: self.updated_by,
        })
    }
}

#[derive(sqlx::FromRow)]
struct RefreshRow {
    id: Uuid,
    workspace_id: Uuid,
    table_id: Uuid,
    trigger: String,
    state: String,
    profile_job: Uuid,
    drift_job: Option<Uuid>,
    error: Option<String>,
    created_at: DateTime<Utc>,
    created_by: String,
    finished_at: Option<DateTime<Utc>>,
}

impl RefreshRow {
    fn into_domain(self) -> AppResult<MonitorRefresh> {
        Ok(MonitorRefresh {
            id: self.id,
            workspace_id: self.workspace_id,
            table_id: self.table_id,
            trigger: RefreshTrigger::parse(&self.trigger).map_err(corrupt)?,
            state: RefreshState::parse(&self.state).map_err(corrupt)?,
            profile_job: self.profile_job,
            drift_job: self.drift_job,
            error: self.error,
            created_at: self.created_at,
            created_by: self.created_by,
            finished_at: self.finished_at,
        })
    }
}

fn doc(m: &StoredMonitor) -> AppResult<Value> {
    serde_json::to_value(&m.definition).map_err(|e| AppError::internal(e.to_string()))
}

impl PgUnitOfWork {
    async fn monitor_where(&mut self, table: Uuid, lock: bool) -> AppResult<Option<StoredMonitor>> {
        let suffix = if lock { " FOR UPDATE" } else { "" };
        let row: Option<MonitorRow> = sqlx::query_as(&format!(
            "SELECT {MONITOR_COLS} FROM quality_monitors WHERE table_id = $1{suffix}"
        ))
        .bind(table)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        row.map(MonitorRow::into_domain).transpose()
    }
}

#[async_trait]
impl QualityMonitorRepository for PgUnitOfWork {
    async fn monitor(&mut self, table: Uuid) -> AppResult<Option<StoredMonitor>> {
        self.monitor_where(table, false).await
    }

    async fn lock_monitor(&mut self, table: Uuid) -> AppResult<Option<StoredMonitor>> {
        self.monitor_where(table, true).await
    }

    async fn insert_monitor(&mut self, m: &StoredMonitor) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO quality_monitors (table_id, account_id, workspace_id, owner, definition, \
                 output_schema_id, profile_table_id, drift_table_id, next_refresh_at, created_at, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(m.table_id)
        .bind(self.tenant.account_id)
        .bind(m.workspace_id)
        .bind(&m.owner)
        .bind(doc(m)?)
        .bind(m.output_schema_id)
        .bind(m.profile_table_id)
        .bind(m.drift_table_id)
        .bind(m.next_refresh_at)
        .bind(m.created_at)
        .bind(&m.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(|e| match db_err(e) {
            AppError::AlreadyExists(_) => {
                AppError::AlreadyExists("ALREADY_EXISTS: the table already has a quality monitor".into())
            }
            other => other,
        })?;
        Ok(())
    }

    async fn update_monitor(&mut self, m: &StoredMonitor) -> AppResult<()> {
        sqlx::query(
            "UPDATE quality_monitors SET definition = $2, profile_table_id = $3, drift_table_id = $4, \
                 next_refresh_at = $5, updated_at = $6, updated_by = $7 WHERE table_id = $1",
        )
        .bind(m.table_id)
        .bind(doc(m)?)
        .bind(m.profile_table_id)
        .bind(m.drift_table_id)
        .bind(m.next_refresh_at)
        .bind(m.updated_at)
        .bind(&m.updated_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_monitor(&mut self, table: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM quality_monitors WHERE table_id = $1")
            .bind(table)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn refreshes(&mut self, table: Uuid, n: usize) -> AppResult<Vec<MonitorRefresh>> {
        let rows: Vec<RefreshRow> = sqlx::query_as(&format!(
            "SELECT {REFRESH_COLS} FROM quality_monitor_refreshes WHERE table_id = $1 \
             ORDER BY created_at DESC, id DESC LIMIT $2"
        ))
        .bind(table)
        .bind(limit(n))
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(RefreshRow::into_domain).collect()
    }

    async fn refresh(&mut self, id: Uuid) -> AppResult<Option<MonitorRefresh>> {
        let row: Option<RefreshRow> = sqlx::query_as(&format!(
            "SELECT {REFRESH_COLS} FROM quality_monitor_refreshes WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        row.map(RefreshRow::into_domain).transpose()
    }

    async fn insert_refresh(&mut self, r: &MonitorRefresh) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO quality_monitor_refreshes (id, account_id, workspace_id, table_id, trigger, state, \
                 profile_job, drift_job, error, created_at, created_by, finished_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(r.id)
        .bind(self.tenant.account_id)
        .bind(r.workspace_id)
        .bind(r.table_id)
        .bind(r.trigger.as_str())
        .bind(r.state.as_str())
        .bind(r.profile_job)
        .bind(r.drift_job)
        .bind(&r.error)
        .bind(r.created_at)
        .bind(&r.created_by)
        .bind(r.finished_at)
        .execute(&mut *self.tx)
        .await
        .map_err(|e| match db_err(e) {
            AppError::AlreadyExists(_) => AppError::FailedPrecondition(
                "FAILED_PRECONDITION: a refresh of this monitor is already pending or running".into(),
            ),
            other => other,
        })?;
        Ok(())
    }

    async fn save_refresh(&mut self, r: &MonitorRefresh) -> AppResult<()> {
        sqlx::query(
            "UPDATE quality_monitor_refreshes SET state = $2, error = $3, finished_at = $4 WHERE id = $1",
        )
        .bind(r.id)
        .bind(r.state.as_str())
        .bind(&r.error)
        .bind(r.finished_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}

/// QualitySchedule over the scheduler pool (role lake_scheduler).
pub struct PgQualitySchedule {
    pool: PgPool,
}

impl PgQualitySchedule {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`).
    pub fn new(pool: PgPool) -> Self {
        PgQualitySchedule { pool }
    }
}

fn item(
    (account_id, workspace_id, table_id, refresh_id): (Uuid, Uuid, Uuid, Option<Uuid>),
) -> MonitorItem {
    MonitorItem {
        tenant: Tenant {
            account_id,
            workspace_id,
        },
        table_id,
        refresh_id,
    }
}

#[async_trait]
impl QualitySchedule for PgQualitySchedule {
    async fn due(&self, now: DateTime<Utc>, n: usize) -> AppResult<Vec<MonitorItem>> {
        let rows: Vec<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT account_id, workspace_id, table_id, NULL::uuid FROM quality_monitors \
             WHERE next_refresh_at <= $1 ORDER BY next_refresh_at LIMIT $2",
        )
        .bind(now)
        .bind(limit(n))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(item).collect())
    }

    async fn active_refreshes(&self, n: usize) -> AppResult<Vec<MonitorItem>> {
        let rows: Vec<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT account_id, workspace_id, table_id, id FROM quality_monitor_refreshes \
             WHERE state IN ('pending', 'running') ORDER BY created_at LIMIT $1",
        )
        .bind(limit(n))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(item).collect())
    }
}
