//! oltp_cleanups (migration 0007): what a cleanup job drops, written with
//! the job by the service that deletes the record, read back at claim time.

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::db_err;
use crate::domain::{CleanupTarget, JobKind, OltpCleanup};
use lake_kernel::application::{AppError, AppResult};

#[derive(sqlx::FromRow)]
struct CleanupRow {
    job_id: Uuid,
    workspace_id: Uuid,
    kind: String,
    record_id: Uuid,
    instance_id: Uuid,
    pg_table: Option<String>,
}

impl TryFrom<CleanupRow> for OltpCleanup {
    type Error = AppError;

    fn try_from(r: CleanupRow) -> Result<Self, AppError> {
        let table = || {
            r.pg_table
                .clone()
                .ok_or_else(|| AppError::internal("oltp cleanup row without its table"))
        };
        let target = match JobKind::parse(&r.kind)
            .map_err(|e| AppError::internal(format!("stored cleanup row is invalid: {e}")))?
        {
            JobKind::SyncTable => CleanupTarget::SyncedTable {
                synced_table_id: r.record_id,
                instance_id: r.instance_id,
                target_table: table()?,
            },
            JobKind::ChangeFeed => CleanupTarget::ChangeFeed {
                change_feed_id: r.record_id,
                instance_id: r.instance_id,
                source_table: table()?,
            },
            JobKind::OltpProvision => CleanupTarget::Instance {
                instance_id: r.instance_id,
            },
            other => {
                return Err(AppError::internal(format!(
                    "oltp cleanup row of kind {}",
                    other.as_str()
                )));
            }
        };
        Ok(OltpCleanup {
            job_id: r.job_id,
            workspace_id: r.workspace_id,
            target,
        })
    }
}

/// (kind, record id, Postgres table) as oltp_cleanups stores them.
fn cleanup_columns(t: &CleanupTarget) -> (JobKind, Uuid, Option<&str>) {
    match t {
        CleanupTarget::SyncedTable {
            synced_table_id,
            target_table,
            ..
        } => (JobKind::SyncTable, *synced_table_id, Some(target_table)),
        CleanupTarget::ChangeFeed {
            change_feed_id,
            source_table,
            ..
        } => (JobKind::ChangeFeed, *change_feed_id, Some(source_table)),
        CleanupTarget::Instance { instance_id } => (JobKind::OltpProvision, *instance_id, None),
    }
}

pub(super) async fn insert(
    tx: &mut Transaction<'static, Postgres>,
    account: Uuid,
    c: &OltpCleanup,
) -> AppResult<()> {
    let (kind, record, pg_table) = cleanup_columns(&c.target);
    sqlx::query(
        "INSERT INTO oltp_cleanups (job_id, account_id, workspace_id, kind, record_id, instance_id, pg_table) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(c.job_id)
    .bind(account)
    .bind(c.workspace_id)
    .bind(kind.as_str())
    .bind(record)
    .bind(c.target.instance_id())
    .bind(pg_table)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub(super) async fn get(
    tx: &mut Transaction<'static, Postgres>,
    job: Uuid,
) -> AppResult<Option<OltpCleanup>> {
    let row: Option<CleanupRow> = sqlx::query_as(
        "SELECT job_id, workspace_id, kind, record_id, instance_id, pg_table FROM oltp_cleanups \
         WHERE job_id = $1",
    )
    .bind(job)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_err)?;
    row.map(OltpCleanup::try_from).transpose()
}
