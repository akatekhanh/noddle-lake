//! MartRepository: serving marts of the calling workspace.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::Mart;
use crate::ports::MartRepository;
use lake_kernel::application::AppResult;

#[derive(sqlx::FromRow)]
struct MartRow {
    id: Uuid,
    workspace_id: Uuid,
    name: String,
    source_table_id: Uuid,
    source_table: String,
    snapshot_id: i64,
    served_snapshot_id: Option<i64>,
    last_job_id: Uuid,
    created_by: String,
    created_at: DateTime<Utc>,
    refreshed_at: Option<DateTime<Utc>>,
}

impl From<MartRow> for Mart {
    fn from(r: MartRow) -> Self {
        Mart {
            id: r.id,
            workspace_id: r.workspace_id,
            name: r.name,
            source_table_id: r.source_table_id,
            source_table: r.source_table,
            snapshot_id: r.snapshot_id,
            served_snapshot_id: r.served_snapshot_id,
            last_job_id: r.last_job_id,
            created_by: r.created_by,
            created_at: r.created_at,
            refreshed_at: r.refreshed_at,
        }
    }
}

const COLS: &str = "id, workspace_id, name, source_table_id, source_table, snapshot_id, served_snapshot_id, \
     last_job_id, created_by, created_at, refreshed_at";

#[async_trait]
impl MartRepository for PgUnitOfWork {
    async fn insert(&mut self, m: &Mart) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO marts (id, account_id, workspace_id, name, source_table_id, source_table, snapshot_id, \
             last_job_id, created_by, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(m.id)
        .bind(self.tenant.account_id)
        .bind(m.workspace_id)
        .bind(&m.name)
        .bind(m.source_table_id)
        .bind(&m.source_table)
        .bind(m.snapshot_id)
        .bind(m.last_job_id)
        .bind(&m.created_by)
        .bind(m.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Mart>> {
        let sql = format!("SELECT {COLS} FROM marts WHERE id = $1");
        let row: Option<MartRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Mart>> {
        let sql = format!(
            "SELECT {COLS} FROM marts WHERE ($1::text IS NULL OR name COLLATE \"C\" > $1) \
             ORDER BY name COLLATE \"C\" LIMIT $2"
        );
        let rows: Vec<MartRow> = sqlx::query_as(&sql)
            .bind(after)
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn update(&mut self, m: &Mart) -> AppResult<()> {
        sqlx::query("UPDATE marts SET snapshot_id = $2, last_job_id = $3 WHERE id = $1")
            .bind(m.id)
            .bind(m.snapshot_id)
            .bind(m.last_job_id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }
}
