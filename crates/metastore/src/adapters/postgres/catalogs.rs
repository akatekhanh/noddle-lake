//! CatalogRepository: accounts, metastores, catalogs, schemas.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use lake_catalog::domain::foreign::{ForeignOrigin, ForeignSource};
use lake_catalog::domain::securable::Audit;
use lake_catalog::domain::{
    BindingType, Catalog, CatalogBinding, IsolationMode, Metastore, Schema, StorageOrphan,
};
use lake_catalog::ports::CatalogRepository;
use lake_kernel::application::AppResult;

#[derive(sqlx::FromRow)]
struct CatalogRow {
    id: Uuid,
    metastore_id: Uuid,
    name: String,
    comment: Option<String>,
    properties: Json<BTreeMap<String, String>>,
    storage_root: String,
    isolation_mode: String,
    owner: String,
    owner_subject: Option<String>,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<String>,
    connection_id: Option<Uuid>,
    foreign_database: Option<String>,
    connection_name: Option<String>,
    database_instance_id: Option<Uuid>,
}

impl From<CatalogRow> for Catalog {
    fn from(r: CatalogRow) -> Self {
        // Migration 0028: the database with exactly one of the connection
        // and the database instance, or none of the three (CHECK).
        let origin = match (r.connection_id, r.database_instance_id) {
            (Some(id), _) => Some(ForeignOrigin::Connection {
                id,
                name: r.connection_name.unwrap_or_default(),
            }),
            (None, Some(id)) => Some(ForeignOrigin::DatabaseInstance { id }),
            (None, None) => None,
        };
        let foreign = match (origin, r.foreign_database) {
            (Some(origin), Some(database)) => Some(ForeignSource { origin, database }),
            _ => None,
        };
        Catalog {
            id: r.id,
            metastore_id: r.metastore_id,
            name: r.name,
            comment: r.comment,
            properties: r.properties.0,
            storage_root: r.storage_root,
            // The column's CHECK admits only the two spellings.
            isolation_mode: IsolationMode::parse(&r.isolation_mode)
                .unwrap_or(IsolationMode::Isolated),
            owner_subject: r.owner_subject,
            foreign,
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

#[derive(sqlx::FromRow)]
struct SchemaRow {
    id: Uuid,
    catalog_id: Uuid,
    catalog_name: String,
    name: String,
    comment: Option<String>,
    properties: Json<BTreeMap<String, String>>,
    owner: String,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<String>,
}

impl From<SchemaRow> for Schema {
    fn from(r: SchemaRow) -> Self {
        Schema {
            id: r.id,
            catalog_id: r.catalog_id,
            catalog_name: r.catalog_name,
            name: r.name,
            comment: r.comment,
            properties: r.properties.0,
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

const CATALOG_COLS: &str = "id, metastore_id, name, comment, properties, storage_root, isolation_mode, owner, owner_subject, created_at, created_by, updated_at, updated_by, \
     connection_id, foreign_database, (SELECT o.name FROM uc_objects o WHERE o.id = catalogs.connection_id) AS connection_name, \
     database_instance_id";
const SCHEMA_SELECT: &str = "SELECT s.id, s.catalog_id, c.name AS catalog_name, s.name, s.comment, s.properties, s.owner, \
     s.created_at, s.created_by, s.updated_at, s.updated_by FROM schemas s JOIN catalogs c ON c.id = s.catalog_id";

#[async_trait]
impl CatalogRepository for PgUnitOfWork {
    async fn metastore(&mut self) -> AppResult<Option<Metastore>> {
        let row: Option<(Uuid, String)> =
            sqlx::query_as("SELECT id, name FROM metastores ORDER BY created_at LIMIT 1")
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(db_err)?;
        Ok(row.map(|(id, name)| Metastore { id, name }))
    }

    async fn insert_metastore(&mut self, m: &Metastore) -> AppResult<()> {
        sqlx::query("INSERT INTO metastores (id, account_id, name) VALUES ($1, $2, $3)")
            .bind(m.id)
            .bind(self.tenant.account_id)
            .bind(&m.name)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn list_catalogs(
        &mut self,
        metastore: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Catalog>> {
        let sql = format!(
            "SELECT {CATALOG_COLS} FROM catalogs WHERE metastore_id = $1 AND ($2::text IS NULL OR name COLLATE \"C\" > $2) \
             ORDER BY name COLLATE \"C\" LIMIT $3"
        );
        let rows: Vec<CatalogRow> = sqlx::query_as(&sql)
            .bind(metastore)
            .bind(after)
            .bind(limit as i64)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn catalog_by_name(&mut self, metastore: Uuid, name: &str) -> AppResult<Option<Catalog>> {
        let sql =
            format!("SELECT {CATALOG_COLS} FROM catalogs WHERE metastore_id = $1 AND name = $2");
        let row: Option<CatalogRow> = sqlx::query_as(&sql)
            .bind(metastore)
            .bind(name)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn insert_catalog(&mut self, c: &Catalog) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO catalogs (id, account_id, metastore_id, name, comment, properties, storage_root, owner, created_at, created_by, isolation_mode, owner_subject, \
             connection_id, foreign_database, database_instance_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)",
        )
        .bind(c.id)
        .bind(self.tenant.account_id)
        .bind(c.metastore_id)
        .bind(&c.name)
        .bind(&c.comment)
        .bind(Json(&c.properties))
        .bind(&c.storage_root)
        .bind(&c.audit.owner)
        .bind(c.audit.created_at)
        .bind(&c.audit.created_by)
        .bind(c.isolation_mode.as_str())
        .bind(&c.owner_subject)
        .bind(c.foreign.as_ref().and_then(ForeignSource::connection_id))
        .bind(c.foreign.as_ref().map(|f| f.database.as_str()))
        .bind(c.foreign.as_ref().and_then(ForeignSource::instance_id))
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_schemas(
        &mut self,
        catalog: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Schema>> {
        let sql = format!(
            "{SCHEMA_SELECT} WHERE s.catalog_id = $1 AND ($2::text IS NULL OR s.name COLLATE \"C\" > $2) \
             ORDER BY s.name COLLATE \"C\" LIMIT $3"
        );
        let rows: Vec<SchemaRow> = sqlx::query_as(&sql)
            .bind(catalog)
            .bind(after)
            .bind(limit as i64)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn schema_by_name(&mut self, catalog: Uuid, name: &str) -> AppResult<Option<Schema>> {
        let sql = format!("{SCHEMA_SELECT} WHERE s.catalog_id = $1 AND s.name = $2");
        let row: Option<SchemaRow> = sqlx::query_as(&sql)
            .bind(catalog)
            .bind(name)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn insert_schema(&mut self, s: &Schema) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO schemas (id, account_id, catalog_id, name, comment, properties, owner, created_at, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(s.id)
        .bind(self.tenant.account_id)
        .bind(s.catalog_id)
        .bind(&s.name)
        .bind(&s.comment)
        .bind(Json(&s.properties))
        .bind(&s.audit.owner)
        .bind(s.audit.created_at)
        .bind(&s.audit.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn update_catalog(&mut self, c: &Catalog) -> AppResult<()> {
        sqlx::query(
            "UPDATE catalogs SET comment = $2, properties = $3, owner = $4, isolation_mode = $5, \
             updated_at = $6, updated_by = $7, owner_subject = $8 WHERE id = $1",
        )
        .bind(c.id)
        .bind(&c.comment)
        .bind(Json(&c.properties))
        .bind(&c.audit.owner)
        .bind(c.isolation_mode.as_str())
        .bind(c.audit.updated_at)
        .bind(&c.audit.updated_by)
        .bind(&c.owner_subject)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn bindings(&mut self, catalog: Uuid) -> AppResult<Vec<CatalogBinding>> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT workspace_id, binding_type FROM catalog_bindings WHERE catalog_id = $1 ORDER BY workspace_id",
        )
        .bind(catalog)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(workspace_id, kind)| {
                Ok(CatalogBinding {
                    workspace_id,
                    binding_type: BindingType::parse(&kind)?,
                })
            })
            .collect()
    }

    async fn put_binding(
        &mut self,
        catalog: Uuid,
        binding: &CatalogBinding,
    ) -> AppResult<Option<BindingType>> {
        let before = self.binding_type(catalog, binding.workspace_id).await?;
        sqlx::query(
            "INSERT INTO catalog_bindings (account_id, catalog_id, workspace_id, binding_type) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (catalog_id, workspace_id) DO UPDATE SET binding_type = EXCLUDED.binding_type",
        )
        .bind(self.tenant.account_id)
        .bind(catalog)
        .bind(binding.workspace_id)
        .bind(binding.binding_type.as_str())
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(before)
    }

    async fn remove_binding(
        &mut self,
        catalog: Uuid,
        workspace: Uuid,
    ) -> AppResult<Option<BindingType>> {
        let row: Option<(String,)> = sqlx::query_as(
            "DELETE FROM catalog_bindings WHERE catalog_id = $1 AND workspace_id = $2 RETURNING binding_type",
        )
        .bind(catalog)
        .bind(workspace)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(k,)| BindingType::parse(&k)).transpose()?)
    }

    async fn delete_schema(&mut self, schema: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM schemas WHERE id = $1")
            .bind(schema)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn delete_catalog(&mut self, catalog: Uuid) -> AppResult<()> {
        // Bindings and a foreign catalog's listing state cascade (0002, 0027).
        sqlx::query("DELETE FROM catalogs WHERE id = $1")
            .bind(catalog)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn record_orphans(&mut self, orphans: &[StorageOrphan]) -> AppResult<()> {
        for o in orphans {
            sqlx::query(
                "INSERT INTO storage_orphans (id, account_id, location, securable_type, securable_id, \
                 full_name, reason, recorded_at, recorded_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(o.id)
            .bind(self.tenant.account_id)
            .bind(&o.location)
            .bind(o.securable.as_str())
            .bind(o.securable_id)
            .bind(&o.full_name)
            .bind(&o.reason)
            .bind(o.recorded_at)
            .bind(&o.recorded_by)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        }
        Ok(())
    }
}

impl PgUnitOfWork {
    async fn binding_type(
        &mut self,
        catalog: Uuid,
        workspace: Uuid,
    ) -> AppResult<Option<BindingType>> {
        let row: Option<(String,)> = sqlx::query_as(
            "SELECT binding_type FROM catalog_bindings WHERE catalog_id = $1 AND workspace_id = $2 FOR UPDATE",
        )
        .bind(catalog)
        .bind(workspace)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(k,)| BindingType::parse(&k)).transpose()?)
    }
}
