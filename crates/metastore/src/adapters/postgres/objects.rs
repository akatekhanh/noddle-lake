//! ObjectRepository: the phase-9 securables and model versions
//! (migration 0015).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use lake_catalog::domain::securable::Audit;
use lake_catalog::domain::{ModelVersion, ObjectSpec, Parent, SecurableKind, UcObject};
use lake_catalog::ports::{ObjectRepository, Scope};
use lake_kernel::application::{AppError, AppResult};

const SELECT: &str = "SELECT o.id, o.metastore_id, o.schema_id, s.catalog_id, c.name AS catalog_name, \
     s.name AS schema_name, o.name, o.comment, o.spec, o.owner, o.owner_subject, o.created_at, \
     o.created_by, o.updated_at, o.updated_by FROM uc_objects o \
     LEFT JOIN schemas s ON s.id = o.schema_id LEFT JOIN catalogs c ON c.id = s.catalog_id";

#[derive(sqlx::FromRow)]
struct ObjectRow {
    id: Uuid,
    metastore_id: Uuid,
    schema_id: Option<Uuid>,
    catalog_id: Option<Uuid>,
    catalog_name: Option<String>,
    schema_name: Option<String>,
    name: String,
    comment: Option<String>,
    spec: Json<ObjectSpec>,
    owner: String,
    owner_subject: String,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<String>,
}

impl From<ObjectRow> for UcObject {
    fn from(r: ObjectRow) -> Self {
        UcObject {
            id: r.id,
            parent: Parent {
                metastore_id: r.metastore_id,
                catalog_id: r.catalog_id,
                schema_id: r.schema_id,
                catalog_name: r.catalog_name,
                schema_name: r.schema_name,
            },
            name: r.name,
            comment: r.comment,
            owner_subject: r.owner_subject,
            spec: r.spec.0,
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

type VersionRow = (
    Uuid,
    i64,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    DateTime<Utc>,
    String,
    Option<serde_json::Value>,
);

fn version(r: VersionRow) -> ModelVersion {
    let (
        model_id,
        version,
        status,
        source,
        storage_location,
        run_id,
        comment,
        created_at,
        created_by,
        agent,
    ) = r;
    // A stored definition was checked when written; one that no longer
    // parses is shown as no definition rather than failing the listing.
    let agent = agent.and_then(|a| serde_json::from_value(a).ok());
    ModelVersion {
        model_id,
        version,
        status,
        source,
        storage_location,
        run_id,
        comment,
        created_at,
        created_by,
        agent,
    }
}

fn scope_id(scope: Scope) -> Uuid {
    match scope {
        Scope::Schema(id) | Scope::Metastore(id) | Scope::Catalog(id) | Scope::Schemas(id) => id,
    }
}

/// The listing's WHERE on scope ($2) and its ordering key.
fn scope_sql(scope: Scope) -> (&'static str, &'static str) {
    const FULL: &str = "(c.name || '.' || s.name || '.' || o.name)";
    match scope {
        Scope::Schema(_) | Scope::Metastore(_) => ("o.parent_id = $2", "o.name"),
        Scope::Catalog(_) => ("s.catalog_id = $2", FULL),
        Scope::Schemas(_) => ("o.metastore_id = $2 AND o.schema_id IS NOT NULL", FULL),
    }
}

#[async_trait]
impl ObjectRepository for PgUnitOfWork {
    async fn list_objects(
        &mut self,
        kind: SecurableKind,
        scope: Scope,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<UcObject>> {
        let (place, key) = scope_sql(scope);
        let sql = format!(
            "{SELECT} WHERE o.kind = $1 AND {place} AND ($3::text IS NULL OR {key} > $3) \
             ORDER BY {key} LIMIT $4"
        );
        let rows: Vec<ObjectRow> = sqlx::query_as(&sql)
            .bind(kind.as_str())
            .bind(scope_id(scope))
            .bind(after)
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn object_by_name(
        &mut self,
        kind: SecurableKind,
        scope: Scope,
        name: &str,
    ) -> AppResult<Option<UcObject>> {
        let sql = format!("{SELECT} WHERE o.kind = $1 AND o.parent_id = $2 AND o.name = $3");
        let row: Option<ObjectRow> = sqlx::query_as(&sql)
            .bind(kind.as_str())
            .bind(scope_id(scope))
            .bind(name)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn insert_object(&mut self, o: &UcObject) -> AppResult<()> {
        let parent = o.parent.schema_id.unwrap_or(o.parent.metastore_id);
        sqlx::query(
            "INSERT INTO uc_objects (id, account_id, kind, metastore_id, schema_id, parent_id, name, \
             comment, spec, owner, owner_subject, created_at, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        )
        .bind(o.id)
        .bind(self.tenant.account_id)
        .bind(o.kind().as_str())
        .bind(o.parent.metastore_id)
        .bind(o.parent.schema_id)
        .bind(parent)
        .bind(&o.name)
        .bind(&o.comment)
        .bind(Json(&o.spec))
        .bind(&o.audit.owner)
        .bind(&o.owner_subject)
        .bind(o.audit.created_at)
        .bind(&o.audit.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn update_object(&mut self, o: &UcObject) -> AppResult<()> {
        sqlx::query(
            "UPDATE uc_objects SET name = $2, comment = $3, spec = $4, owner = $5, \
             owner_subject = $6, updated_at = $7, updated_by = $8 WHERE id = $1",
        )
        .bind(o.id)
        .bind(&o.name)
        .bind(&o.comment)
        .bind(Json(&o.spec))
        .bind(&o.audit.owner)
        .bind(&o.owner_subject)
        .bind(o.audit.updated_at)
        .bind(&o.audit.updated_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_object(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM uc_objects WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn locations_using(&mut self, credential: Uuid) -> AppResult<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM uc_objects WHERE kind = 'external_location' \
             AND spec->>'credential_id' = $1 ORDER BY name",
        )
        .bind(credential.to_string())
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(n,)| n).collect())
    }

    async fn model_versions(&mut self, model: Uuid) -> AppResult<Vec<ModelVersion>> {
        let rows: Vec<VersionRow> = sqlx::query_as(
            "SELECT model_id, version, status, source, storage_location, run_id, comment, \
             created_at, created_by, agent FROM uc_model_versions WHERE model_id = $1 \
             ORDER BY version DESC",
        )
        .bind(model)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(version).collect())
    }

    async fn insert_model_version(&mut self, v: &ModelVersion) -> AppResult<()> {
        let done = sqlx::query(
            "INSERT INTO uc_model_versions (account_id, model_id, version, status, source, \
             storage_location, run_id, comment, created_at, created_by, kind, agent) \
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12 WHERE $3 = 1 + coalesce( \
             (SELECT max(version) FROM uc_model_versions WHERE model_id = $2), 0)",
        )
        .bind(self.tenant.account_id)
        .bind(v.model_id)
        .bind(v.version)
        .bind(&v.status)
        .bind(&v.source)
        .bind(&v.storage_location)
        .bind(&v.run_id)
        .bind(&v.comment)
        .bind(v.created_at)
        .bind(&v.created_by)
        .bind(v.kind())
        .bind(
            v.agent
                .as_ref()
                .map(serde_json::to_value)
                .transpose()
                .map_err(|e| AppError::internal(format!("agent definition: {e}")))?,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        if done.rows_affected() == 0 {
            return Err(AppError::AlreadyExists(
                "ALREADY_EXISTS: another version was registered at the same time; retry".into(),
            ));
        }
        Ok(())
    }
}
