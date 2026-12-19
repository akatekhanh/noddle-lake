//! MetricViewRepository (migration 0041): one definition row per metric
//! view table entry.

use async_trait::async_trait;
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use lake_catalog::domain::metric_view::{METRIC_VIEW_TYPE, MetricViewSpec};
use lake_catalog::ports::{MetricViewRepository, StoredDefinition};
use lake_kernel::application::{AppError, AppResult};

#[derive(sqlx::FromRow)]
struct DefinitionRow {
    table_id: Uuid,
    yaml: String,
    definition: Json<MetricViewSpec>,
    sources: Vec<String>,
}

#[async_trait]
impl MetricViewRepository for PgUnitOfWork {
    async fn definition(&mut self, table: Uuid) -> AppResult<Option<StoredDefinition>> {
        let row: Option<DefinitionRow> = sqlx::query_as(
            "SELECT table_id, yaml, definition, sources FROM metric_views WHERE table_id = $1",
        )
        .bind(table)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|r| StoredDefinition {
            table_id: r.table_id,
            yaml: r.yaml,
            spec: r.definition.0,
            sources: r.sources,
        }))
    }

    async fn put_definition(&mut self, d: &StoredDefinition) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO metric_views (table_id, account_id, yaml, definition, sources, updated_at) \
             VALUES ($1, $2, $3, $4, $5, now()) \
             ON CONFLICT (table_id) DO UPDATE SET yaml = EXCLUDED.yaml, \
             definition = EXCLUDED.definition, sources = EXCLUDED.sources, updated_at = now()",
        )
        .bind(d.table_id)
        .bind(self.tenant.account_id)
        .bind(&d.yaml)
        .bind(Json(&d.spec))
        .bind(&d.sources)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_definition(&mut self, table: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM metric_views WHERE table_id = $1")
            .bind(table)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn touch_entry(
        &mut self,
        table: Uuid,
        comment: Option<&str>,
        updated_by: &str,
    ) -> AppResult<()> {
        let done = sqlx::query(
            "UPDATE tables SET comment = $2, updated_at = now(), updated_by = $3 \
             WHERE id = $1 AND table_type = $4",
        )
        .bind(table)
        .bind(comment)
        .bind(updated_by)
        .bind(METRIC_VIEW_TYPE)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        if done.rows_affected() == 0 {
            return Err(AppError::internal(format!(
                "metric view entry {table} vanished"
            )));
        }
        Ok(())
    }
}
