//! TableRepository, including compare-and-swap of the Iceberg metadata pointer.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use lake_catalog::domain::securable::Audit;
use lake_catalog::domain::{Table, TableState};
use lake_catalog::ports::{PointerSwap, TableRepository};
use lake_kernel::application::AppResult;

#[derive(sqlx::FromRow)]
struct TableRow {
    id: Uuid,
    schema_id: Uuid,
    catalog_id: Uuid,
    catalog_name: String,
    schema_name: String,
    name: String,
    table_type: String,
    data_source_format: String,
    storage_location: String,
    comment: Option<String>,
    properties: Json<BTreeMap<String, String>>,
    state: String,
    metadata_location: Option<String>,
    metadata: Option<Value>,
    version: i64,
    owner: String,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<String>,
}

impl From<TableRow> for Table {
    fn from(r: TableRow) -> Self {
        Table {
            id: r.id,
            schema_id: r.schema_id,
            catalog_id: r.catalog_id,
            catalog_name: r.catalog_name,
            schema_name: r.schema_name,
            name: r.name,
            table_type: r.table_type,
            data_source_format: r.data_source_format,
            storage_location: r.storage_location,
            comment: r.comment,
            properties: r.properties.0,
            state: if r.state == "staged" {
                TableState::Staged
            } else {
                TableState::Active
            },
            metadata_location: r.metadata_location,
            metadata: r.metadata,
            version: r.version,
            audit: Audit {
                owner: r.owner,
                created_at: r.created_at,
                created_by: r.created_by,
                updated_at: r.updated_at,
                updated_by: r.updated_by,
            },
        }
    }
}

const SELECT: &str = "SELECT t.id, t.schema_id, s.catalog_id, c.name AS catalog_name, s.name AS schema_name, t.name, \
     t.table_type, t.data_source_format, t.storage_location, t.comment, t.properties, t.state, t.metadata_location, \
     t.metadata, t.version, t.owner, t.created_at, t.created_by, t.updated_at, t.updated_by \
     FROM tables t JOIN schemas s ON s.id = t.schema_id JOIN catalogs c ON c.id = s.catalog_id";

#[async_trait]
impl TableRepository for PgUnitOfWork {
    async fn list_tables(
        &mut self,
        schema: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Table>> {
        let sql = format!(
            "{SELECT} WHERE t.schema_id = $1 AND t.state = 'active' AND ($2::text IS NULL OR t.name COLLATE \"C\" > $2) \
             ORDER BY t.name COLLATE \"C\" LIMIT $3"
        );
        let rows: Vec<TableRow> = sqlx::query_as(&sql)
            .bind(schema)
            .bind(after)
            .bind(limit as i64)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn table_by_name(
        &mut self,
        schema: Uuid,
        name: &str,
        include_staged: bool,
    ) -> AppResult<Option<Table>> {
        let sql = format!(
            "{SELECT} WHERE t.schema_id = $1 AND t.name = $2 AND ($3 OR t.state = 'active')"
        );
        let row: Option<TableRow> = sqlx::query_as(&sql)
            .bind(schema)
            .bind(name)
            .bind(include_staged)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn table_by_id(&mut self, id: Uuid) -> AppResult<Option<Table>> {
        let sql = format!("{SELECT} WHERE t.id = $1");
        let row: Option<TableRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn insert_table(&mut self, t: &Table) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO tables (id, account_id, schema_id, name, table_type, data_source_format, storage_location, comment, \
             properties, owner, state, metadata_location, metadata, version, created_at, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        )
        .bind(t.id)
        .bind(self.tenant.account_id)
        .bind(t.schema_id)
        .bind(&t.name)
        .bind(&t.table_type)
        .bind(&t.data_source_format)
        .bind(&t.storage_location)
        .bind(&t.comment)
        .bind(Json(&t.properties))
        .bind(&t.audit.owner)
        .bind(match t.state {
            TableState::Staged => "staged",
            TableState::Active => "active",
        })
        .bind(&t.metadata_location)
        .bind(&t.metadata)
        .bind(t.version)
        .bind(t.audit.created_at)
        .bind(&t.audit.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn compare_and_swap(&mut self, swap: &PointerSwap<'_>) -> AppResult<bool> {
        let done = sqlx::query(
            "UPDATE tables SET metadata_location = $3, metadata = $4, version = version + 1, state = 'active', \
             updated_at = now(), updated_by = $5, comment = CASE WHEN $6 THEN $7 ELSE comment END \
             WHERE id = $1 AND version = $2",
        )
        .bind(swap.table_id)
        .bind(swap.expected_version)
        .bind(swap.metadata_location)
        .bind(swap.metadata)
        .bind(swap.updated_by)
        .bind(swap.comment.is_some())
        .bind(swap.comment.flatten())
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn delete_table(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM tables WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn staged_tables(&mut self, schema: Uuid) -> AppResult<Vec<Table>> {
        let sql = format!(
            "{SELECT} WHERE t.schema_id = $1 AND t.state = 'staged' ORDER BY t.name COLLATE \"C\""
        );
        let rows: Vec<TableRow> = sqlx::query_as(&sql)
            .bind(schema)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}
