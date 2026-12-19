//! Online tables (migration 0047, phase 17 P17c): synced tables marked as
//! the online copy of a feature table, one per feature table and workspace.
//! RLS scopes every statement to the calling workspace.

use uuid::Uuid;

use super::oltp::{SYNCED_COLS, SyncedRow};
use super::{PgUnitOfWork, db_err};
use crate::domain::SyncedTable;
use lake_kernel::application::AppResult;

pub(super) async fn insert(
    uow: &mut PgUnitOfWork,
    (synced_table, feature_table): (Uuid, Uuid),
    created_by: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO online_tables (synced_table_id, account_id, workspace_id, feature_table_id, \
         created_by) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(synced_table)
    .bind(uow.tenant.account_id)
    .bind(uow.tenant.workspace_id)
    .bind(feature_table)
    .bind(created_by)
    .execute(&mut *uow.tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// The synced tables marked online, optionally of one feature table only.
pub(super) async fn list(
    uow: &mut PgUnitOfWork,
    feature_table: Option<Uuid>,
) -> AppResult<Vec<SyncedTable>> {
    let sql = format!(
        "SELECT {SYNCED_COLS} FROM synced_tables WHERE id IN \
         (SELECT synced_table_id FROM online_tables \
          WHERE $1::uuid IS NULL OR feature_table_id = $1) \
         ORDER BY source_table COLLATE \"C\", id"
    );
    let rows: Vec<SyncedRow> = sqlx::query_as(&sql)
        .bind(feature_table)
        .fetch_all(&mut *uow.tx)
        .await
        .map_err(db_err)?;
    rows.into_iter().map(SyncedRow::into_domain).collect()
}
