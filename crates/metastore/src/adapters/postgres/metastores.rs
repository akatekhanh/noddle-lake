//! MetastoreRepository: the account console's view of its metastores
//! (migration 0009 columns), inside the tenant's transaction.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::MetastoreRecord;
use crate::ports::MetastoreRepository;
use lake_kernel::application::AppResult;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    region: Option<String>,
    owner: Option<String>,
    owner_subject: Option<String>,
    storage_root: Option<String>,
    external_access_enabled: bool,
    created_at: DateTime<Utc>,
    created_by: Option<String>,
    updated_at: Option<DateTime<Utc>>,
}

impl From<Row> for MetastoreRecord {
    fn from(r: Row) -> Self {
        MetastoreRecord {
            id: r.id,
            name: r.name,
            region: r.region,
            owner: r.owner,
            owner_subject: r.owner_subject,
            storage_root: r.storage_root,
            external_access_enabled: r.external_access_enabled,
            created_at: r.created_at,
            created_by: r.created_by,
            updated_at: r.updated_at,
        }
    }
}

const COLS: &str = "id, name, region, owner, owner_subject, storage_root, external_access_enabled, \
     created_at, created_by, updated_at";

#[async_trait]
impl MetastoreRepository for PgUnitOfWork {
    async fn list(&mut self) -> AppResult<Vec<MetastoreRecord>> {
        let sql = format!("SELECT {COLS} FROM metastores ORDER BY name");
        let rows: Vec<Row> = sqlx::query_as(&sql)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<MetastoreRecord>> {
        let sql = format!("SELECT {COLS} FROM metastores WHERE id = $1");
        let row: Option<Row> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn save(&mut self, m: &MetastoreRecord) -> AppResult<()> {
        sqlx::query(
            "UPDATE metastores SET owner = $2, owner_subject = $3, region = $4, storage_root = $5, \
             external_access_enabled = $6, created_by = coalesce(created_by, $7), updated_at = $8 WHERE id = $1",
        )
        .bind(m.id)
        .bind(&m.owner)
        .bind(&m.owner_subject)
        .bind(&m.region)
        .bind(&m.storage_root)
        .bind(m.external_access_enabled)
        .bind(&m.created_by)
        .bind(m.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn catalog_count(&mut self, id: Uuid) -> AppResult<i64> {
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM catalogs WHERE metastore_id = $1")
            .bind(id)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(n)
    }
}
