//! SystemTableStore as role lake_scheduler (migration 0008): the system
//! tables' sources across every workspace of an account and their export
//! cursors. lake_scheduler sees every tenant's rows, so every statement
//! names its account explicitly - from the caller, or, for an export job's
//! rows, from the job's own row (never from its payload).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::audit::{AUDIT_COLS, AuditRow};
use super::db_err;
use crate::domain::system_export::{GatewayCue, Recorded, StatementCue};
use crate::domain::system_tables::AUDIT;
use crate::domain::{
    AuditEvent, ExportRange, JobKind, JobRun, JobStatus, SourceRows, SystemSource, SystemTable,
};
use crate::ports::{ExportState, SystemTableStore};
use lake_kernel::application::AppResult;
use lake_kernel::domain::principal::SYSTEM_PRINCIPAL;

pub struct PgSystemTables {
    pool: PgPool,
    /// lake_platform: the sources of system.billing.usage and
    /// system.billing.list_prices, platform.usage_records (migration 0026)
    /// and platform.billing_list_prices (0034), which lake_scheduler cannot
    /// read.
    platform: PgPool,
}

impl PgSystemTables {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`),
    /// `platform` as lake_platform (see `connect_platform`).
    pub fn new(pool: PgPool, platform: PgPool) -> Self {
        PgSystemTables { pool, platform }
    }

    /// The pool that reads a table's source.
    fn source_pool(&self, table: &SystemTable) -> &PgPool {
        match table.source {
            SystemSource::BillingUsage | SystemSource::BillingListPrices => &self.platform,
            _ => &self.pool,
        }
    }
}

const EXPORT_KIND: &str = "system_export";

/// The source rows of a table past a cursor, leaving out what the spec
/// excludes: `$1` account, `$2` cursor, `$3` the excluded principal or kind.
fn source(table: &SystemTable) -> (&'static str, &'static str, &'static str) {
    match table.source {
        SystemSource::Audit => ("audit_events", "seq", "principal IS DISTINCT FROM $3"),
        SystemSource::JobRuns => ("jobs", "change_seq", "kind <> $3"),
        SystemSource::QueryHistory => ("query_history", "seq", "status <> $3"),
        SystemSource::GatewayRequests => (
            "serving_endpoint_usage",
            "seq",
            "principal IS DISTINCT FROM $3 AND endpoint_id IN (SELECT id FROM serving_endpoints \
             WHERE (config->>'payload_logging')::boolean)",
        ),
        // Every usage record; $3 is never NULL, so this keeps them all.
        SystemSource::BillingUsage => ("platform.usage_records", "seq", "$3::text IS NOT NULL"),
        SystemSource::BillingListPrices => (
            "platform.billing_list_prices",
            "seq",
            "$3::text IS NOT NULL",
        ),
    }
}

fn excluded(table: &SystemTable) -> &'static str {
    match table.source {
        SystemSource::Audit | SystemSource::GatewayRequests => SYSTEM_PRINCIPAL,
        SystemSource::JobRuns => EXPORT_KIND,
        // Only finished statements: a running one is cued once it ends.
        SystemSource::QueryHistory => "running",
        SystemSource::BillingUsage | SystemSource::BillingListPrices => "",
    }
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

const RUN_COLS: &str = "j.id, j.account_id, j.workspace_id, j.kind, j.status, j.owner, j.run_as, \
     j.attempt, j.max_attempts, j.error, j.created_at, j.finished_at, j.updated_at, \
     w.workflow_id, w.run_id AS workflow_run_id";

/// The workflow task run of a job (`j`), if any, as `w`: from the
/// append-only workflow_task_jobs (migration 0022), so a job a repair
/// replaced keeps its link.
const RUN_WORKFLOW: &str = "LEFT JOIN LATERAL (SELECT r.workflow_id, t.run_id \
     FROM workflow_task_jobs t JOIN workflow_runs r ON r.id = t.run_id \
     WHERE t.job_id = j.id LIMIT 1) w ON true";

#[derive(sqlx::FromRow)]
struct RunRow {
    id: Uuid,
    account_id: Uuid,
    workspace_id: Uuid,
    kind: String,
    status: String,
    owner: String,
    run_as: String,
    attempt: i32,
    max_attempts: i32,
    error: Option<String>,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
    workflow_id: Option<Uuid>,
    workflow_run_id: Option<Uuid>,
}

impl From<RunRow> for JobRun {
    fn from(r: RunRow) -> Self {
        JobRun {
            job_id: r.id,
            account_id: r.account_id,
            workspace_id: r.workspace_id,
            kind: r.kind,
            status: r.status,
            owner: r.owner,
            run_as: r.run_as,
            attempt: r.attempt,
            max_attempts: r.max_attempts,
            error: r.error,
            created_at: r.created_at,
            finished_at: r.finished_at,
            updated_at: r.updated_at,
            workflow_id: r.workflow_id,
            workflow_run_id: r.workflow_run_id,
        }
    }
}

impl PgSystemTables {
    async fn last_job(&self, account: Uuid, table: &str) -> AppResult<Option<(Uuid, JobStatus)>> {
        let row: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT id, status FROM jobs WHERE account_id = $1 AND kind = $2 \
             AND payload->>'system_table' = $3 ORDER BY created_at DESC, id DESC LIMIT 1",
        )
        .bind(account)
        .bind(JobKind::SystemExport.as_str())
        .bind(table)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(|(id, s)| Ok((id, JobStatus::parse(&s)?)))
            .transpose()
    }

    /// The account of an export job, from the job's own row.
    async fn job_account(&self, job: Uuid) -> AppResult<Uuid> {
        let (account,): (Uuid,) = sqlx::query_as("SELECT account_id FROM jobs WHERE id = $1")
            .bind(job)
            .fetch_one(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(account)
    }

    async fn audit_rows(&self, job: Uuid, r: &ExportRange, n: usize) -> AppResult<SourceRows> {
        let sql = format!(
            "SELECT {AUDIT_COLS} FROM audit_events \
             WHERE account_id = (SELECT account_id FROM jobs WHERE id = $1) \
             AND seq > $2 AND seq <= $3 AND principal IS DISTINCT FROM $4 ORDER BY seq LIMIT $5"
        );
        let rows: Vec<AuditRow> = sqlx::query_as(&sql)
            .bind(job)
            .bind(r.from)
            .bind(r.to)
            .bind(SYSTEM_PRINCIPAL)
            .bind(limit(n))
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(SourceRows::Audit(
            rows.into_iter().map(AuditEvent::from).collect(),
        ))
    }

    async fn run_rows(&self, job: Uuid, r: &ExportRange, n: usize) -> AppResult<SourceRows> {
        let sql = format!(
            "SELECT {RUN_COLS} FROM jobs j {RUN_WORKFLOW} \
             WHERE j.account_id = (SELECT account_id FROM jobs WHERE id = $1) \
             AND j.change_seq > $2 AND j.change_seq <= $3 AND j.kind <> $4 \
             ORDER BY j.change_seq LIMIT $5"
        );
        let rows: Vec<RunRow> = sqlx::query_as(&sql)
            .bind(job)
            .bind(r.from)
            .bind(r.to)
            .bind(EXPORT_KIND)
            .bind(limit(n))
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(SourceRows::JobRuns(
            rows.into_iter().map(JobRun::from).collect(),
        ))
    }
}

impl PgSystemTables {
    /// Ids of payload-logged gateway calls in the range (M1 only).
    async fn gateway_cues(&self, job: Uuid, r: &ExportRange, n: usize) -> AppResult<SourceRows> {
        let (from, _, keep) = source(&r.table);
        let keep = keep.replace("$3", "$4");
        let sql = format!(
            "SELECT request_id, workspace_id, at FROM {from} \
             WHERE account_id = (SELECT account_id FROM jobs WHERE id = $1) \
             AND seq > $2 AND seq <= $3 AND {keep} ORDER BY seq LIMIT $5"
        );
        let rows: Vec<(Uuid, Uuid, DateTime<Utc>)> = sqlx::query_as(&sql)
            .bind(job)
            .bind(r.from)
            .bind(r.to)
            .bind(SYSTEM_PRINCIPAL)
            .bind(limit(n))
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(SourceRows::GatewayRequests(
            rows.into_iter()
                .map(|(request_id, workspace_id, at)| GatewayCue {
                    request_id,
                    workspace_id,
                    at,
                })
                .collect(),
        ))
    }
}

impl PgSystemTables {
    /// Ids of finished warehouse statements in the range (M1 only).
    async fn statement_cues(&self, job: Uuid, r: &ExportRange, n: usize) -> AppResult<SourceRows> {
        let rows: Vec<(Uuid, Uuid, i64)> = sqlx::query_as(
            "SELECT statement_id, workspace_id, started_at FROM query_history \
             WHERE account_id = (SELECT account_id FROM jobs WHERE id = $1) \
             AND seq > $2 AND seq <= $3 AND status <> 'running' ORDER BY seq LIMIT $4",
        )
        .bind(job)
        .bind(r.from)
        .bind(r.to)
        .bind(limit(n))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(SourceRows::Statements(
            rows.into_iter()
                .map(|(statement_id, workspace_id, started)| StatementCue {
                    statement_id,
                    workspace_id,
                    started_at: DateTime::from_timestamp_millis(started).unwrap_or_default(),
                })
                .collect(),
        ))
    }
}

#[async_trait]
impl SystemTableStore for PgSystemTables {
    async fn accounts(&self) -> AppResult<Vec<Uuid>> {
        let rows: Vec<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM accounts WHERE status IN ('trial', 'active', 'closing') ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    async fn state(&self, account: Uuid, table: &SystemTable) -> AppResult<ExportState> {
        let row: Option<(i64, Option<DateTime<Utc>>)> = sqlx::query_as(
            "SELECT export_cursor, last_exported_at FROM system_exports \
             WHERE account_id = $1 AND table_name = $2",
        )
        .bind(account)
        .bind(table.name)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        let (cursor, last_exported_at) = row.unwrap_or((0, None));
        Ok(ExportState {
            cursor,
            last_exported_at,
            last_job: self.last_job(account, table.name).await?,
        })
    }

    async fn pending(&self, account: Uuid, table: &SystemTable, cursor: i64) -> AppResult<i64> {
        let (from, col, keep) = source(table);
        let sql =
            format!("SELECT count(*) FROM {from} WHERE account_id = $1 AND {col} > $2 AND {keep}");
        let (n,): (i64,) = sqlx::query_as(&sql)
            .bind(account)
            .bind(cursor)
            .bind(excluded(table))
            .fetch_one(self.source_pool(table))
            .await
            .map_err(db_err)?;
        Ok(n)
    }

    async fn recorded(
        &self,
        account: Uuid,
        table: &SystemTable,
        cursor: i64,
        n: usize,
    ) -> AppResult<Vec<Recorded>> {
        let (from, col, keep) = source(table);
        let at = match table.source {
            SystemSource::Audit => "event_time",
            SystemSource::JobRuns => "updated_at",
            SystemSource::QueryHistory => "changed_at",
            SystemSource::GatewayRequests => "at",
            SystemSource::BillingUsage | SystemSource::BillingListPrices => "recorded_at",
        };
        let sql = format!(
            "SELECT {col}, {at} FROM {from} WHERE account_id = $1 AND {col} > $2 AND {keep} \
             ORDER BY {col} LIMIT $4"
        );
        sqlx::query_as(&sql)
            .bind(account)
            .bind(cursor)
            .bind(excluded(table))
            .bind(limit(n))
            .fetch_all(self.source_pool(table))
            .await
            .map_err(db_err)
    }

    async fn rows(&self, job: Uuid, range: &ExportRange, n: usize) -> AppResult<SourceRows> {
        match range.table.source {
            SystemSource::Audit => self.audit_rows(job, range, n).await,
            SystemSource::JobRuns => self.run_rows(job, range, n).await,
            SystemSource::QueryHistory => self.statement_cues(job, range, n).await,
            SystemSource::GatewayRequests => self.gateway_cues(job, range, n).await,
            SystemSource::BillingUsage => {
                let account = self.job_account(job).await?;
                super::system_usage::usage_rows(&self.platform, account, range, n).await
            }
            SystemSource::BillingListPrices => {
                let account = self.job_account(job).await?;
                super::system_prices::price_rows(&self.platform, account, range, n).await
            }
        }
    }

    async fn purge_audit(&self, before: DateTime<Utc>) -> AppResult<u64> {
        let done = sqlx::query(
            "DELETE FROM audit_events a USING system_exports s \
             WHERE s.account_id = a.account_id AND s.table_name = $1 \
             AND a.seq <= s.export_cursor AND a.event_time < $2",
        )
        .bind(AUDIT.name)
        .bind(before)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected())
    }
}
