//! CatalogRepository: accounts, metastores, catalogs, schemas.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::application::AppResult;
use crate::domain::securable::Audit;
use crate::domain::{Catalog, Metastore, Schema};
use crate::ports::CatalogRepository;

#[derive(sqlx::FromRow)]
struct CatalogRow {
    id: Uuid,
    metastore_id: Uuid,
    name: String,
    comment: Option<String>,
    properties: Json<BTreeMap<String, String>>,
    storage_root: String,
    owner: String,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<String>,
}

impl From<CatalogRow> for Catalog {
    fn from(r: CatalogRow) -> Self {
        Catalog {
            id: r.id,
            metastore_id: r.metastore_id,
            name: r.name,
            comment: r.comment,
            properties: r.properties.0,
            storage_root: r.storage_root,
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

const CATALOG_COLS: &str = "id, metastore_id, name, comment, properties, storage_root, owner, created_at, created_by, updated_at, updated_by";
const SCHEMA_SELECT: &str = "SELECT s.id, s.catalog_id, c.name AS catalog_name, s.name, s.comment, s.properties, s.owner, \
     s.created_at, s.created_by, s.updated_at, s.updated_by FROM schemas s JOIN catalogs c ON c.id = s.catalog_id";

#[async_trait]
impl CatalogRepository for PgUnitOfWork {
    async fn ensure_account(&mut self, name: &str) -> AppResult<()> {
        sqlx::query("INSERT INTO accounts (id, name) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING")
            .bind(self.tenant.account_id)
            .bind(name)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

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
            "INSERT INTO catalogs (id, account_id, metastore_id, name, comment, properties, storage_root, owner, created_at, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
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
}
