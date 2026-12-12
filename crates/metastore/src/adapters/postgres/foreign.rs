//! Foreign catalogs' listing state (migrations 0027, 0028): ForeignRepository in
//! the tenant's transaction, and the claim of pending listings across
//! accounts as lake_scheduler for the query gateways' channel.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::ports::{ForeignSyncQueue, ForeignSyncWork};
use lake_catalog::domain::foreign::SyncState;
use lake_catalog::ports::{ForeignRepository, SyncRequest};
use lake_kernel::application::AppResult;

#[async_trait]
impl ForeignRepository for PgUnitOfWork {
    async fn foreign_catalog_name(&mut self, catalog: Uuid) -> AppResult<Option<String>> {
        let row: Option<(String,)> = sqlx::query_as(
            "SELECT name FROM catalogs WHERE id = $1 AND foreign_database IS NOT NULL",
        )
        .bind(catalog)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(name,)| name))
    }

    async fn sync_state(&mut self, catalog: Uuid) -> AppResult<Option<SyncState>> {
        type Row = (Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<String>);
        let row: Option<Row> = sqlx::query_as(
            "SELECT synced_at, requested_at, error FROM foreign_catalog_syncs WHERE catalog_id = $1",
        )
        .bind(catalog)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(synced_at, requested_at, error)| SyncState {
            synced_at,
            requested_at,
            error,
        }))
    }

    async fn request_sync(&mut self, r: &SyncRequest) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO foreign_catalog_syncs (catalog_id, account_id, workspace_id, connection_id, connection_type, \
             options, database, requested_at, database_instance_id) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
             ON CONFLICT (catalog_id) DO UPDATE SET workspace_id = EXCLUDED.workspace_id, \
             connection_id = EXCLUDED.connection_id, database_instance_id = EXCLUDED.database_instance_id, \
             connection_type = EXCLUDED.connection_type, \
             options = EXCLUDED.options, database = EXCLUDED.database, \
             requested_at = COALESCE(foreign_catalog_syncs.requested_at, EXCLUDED.requested_at)",
        )
        .bind(r.catalog_id)
        .bind(self.tenant.account_id)
        .bind(r.workspace_id)
        .bind(r.connection_id)
        .bind(&r.connection_type)
        .bind(Json(&r.options))
        .bind(&r.database)
        .bind(r.at)
        .bind(r.instance_id)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn finish_sync(
        &mut self,
        catalog: Uuid,
        at: DateTime<Utc>,
        error: Option<&str>,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE foreign_catalog_syncs SET synced_at = $2, error = $3, requested_at = NULL, \
             claimed_at = NULL WHERE catalog_id = $1",
        )
        .bind(catalog)
        .bind(at)
        .bind(error)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn set_table_metadata(
        &mut self,
        table: Uuid,
        metadata: &Value,
        at: DateTime<Utc>,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE tables SET metadata = $2, version = version + 1, updated_at = $3, \
             updated_by = owner WHERE id = $1 AND table_type = 'FOREIGN'",
        )
        .bind(table)
        .bind(metadata)
        .bind(at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_schema(&mut self, schema: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM schemas WHERE id = $1")
            .bind(schema)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn catalogs_using(&mut self, connection: Uuid) -> AppResult<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM catalogs WHERE connection_id = $1 ORDER BY name COLLATE \"C\"",
        )
        .bind(connection)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(n,)| n).collect())
    }

    async fn catalog_of_instance(&mut self, instance: Uuid) -> AppResult<Option<String>> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT name FROM catalogs WHERE database_instance_id = $1")
                .bind(instance)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(db_err)?;
        Ok(row.map(|(n,)| n))
    }

    async fn delete_catalog(&mut self, catalog: Uuid) -> AppResult<()> {
        // Bindings and the listing state cascade (0002, 0027).
        sqlx::query("DELETE FROM catalogs WHERE id = $1 AND foreign_database IS NOT NULL")
            .bind(catalog)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }
}

/// Pending listings of every account, claimed as lake_scheduler.
pub struct PgForeignSyncQueue {
    pool: PgPool,
}

impl PgForeignSyncQueue {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`).
    pub fn new(pool: PgPool) -> Self {
        PgForeignSyncQueue { pool }
    }
}

#[derive(sqlx::FromRow)]
struct WorkRow {
    catalog_id: Uuid,
    account_id: Uuid,
    workspace_id: Uuid,
    connection_id: Option<Uuid>,
    database_instance_id: Option<Uuid>,
    connection_type: String,
    options: Json<BTreeMap<String, String>>,
    database: String,
    claimed_at: DateTime<Utc>,
}

#[async_trait]
impl ForeignSyncQueue for PgForeignSyncQueue {
    async fn claim(
        &self,
        account: Option<Uuid>,
        limit: usize,
        lease: Duration,
    ) -> AppResult<Vec<ForeignSyncWork>> {
        let rows: Vec<WorkRow> = sqlx::query_as(
            "UPDATE foreign_catalog_syncs f SET claimed_at = now() \
             WHERE f.catalog_id IN ( \
               SELECT catalog_id FROM foreign_catalog_syncs \
               WHERE requested_at IS NOT NULL AND ($1::uuid IS NULL OR account_id = $1) \
                 AND (claimed_at IS NULL OR claimed_at < now() - make_interval(secs => $2)) \
               ORDER BY requested_at LIMIT $3 FOR UPDATE SKIP LOCKED) \
             RETURNING f.catalog_id, f.account_id, f.workspace_id, f.connection_id, f.database_instance_id, \
               f.connection_type, f.options, f.database, f.claimed_at",
        )
        .bind(account)
        .bind(lease.num_seconds() as f64)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| ForeignSyncWork {
                catalog_id: r.catalog_id,
                account_id: r.account_id,
                workspace_id: r.workspace_id,
                connection_id: r.connection_id,
                instance_id: r.database_instance_id,
                connection_type: r.connection_type,
                options: r.options.0,
                database: r.database,
                claimed_at: r.claimed_at,
            })
            .collect())
    }
}
