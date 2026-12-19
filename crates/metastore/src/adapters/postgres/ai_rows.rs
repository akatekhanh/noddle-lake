//! Rows of the AI tables (migration 0017) and the by-id and ACL queries
//! the permissions API uses (business-spec ai.object_ids).

use chrono::{DateTime, Utc};
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::ai::{
    EmbeddingSource, EndpointState, IndexStatus, InferenceTables, ServingConfig, ServingEndpoint,
    SyncMode, VectorEndpoint, VectorIndex,
};
use lake_kernel::application::{AppError, AppResult};

pub(super) fn corrupt(e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("stored AI row is invalid: {e}"))
}

pub(super) const ENDPOINT_COLS: &str = "id, workspace_id, name, state, config, creator, created_at, \
     updated_at, payload_table_id, traces_table_id";

#[derive(sqlx::FromRow)]
pub(super) struct EndpointRow {
    id: Uuid,
    workspace_id: Uuid,
    name: String,
    state: String,
    config: Json<ServingConfig>,
    creator: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    payload_table_id: Option<Uuid>,
    traces_table_id: Option<Uuid>,
}

impl From<EndpointRow> for ServingEndpoint {
    fn from(r: EndpointRow) -> Self {
        ServingEndpoint {
            id: r.id,
            workspace_id: r.workspace_id,
            name: r.name,
            state: EndpointState::parse(&r.state),
            config: r.config.0,
            creator: r.creator,
            created_at: r.created_at,
            updated_at: r.updated_at,
            tables: InferenceTables {
                payload: r.payload_table_id,
                traces: r.traces_table_id,
            },
        }
    }
}

pub(super) const INDEX_COLS: &str = "i.id, i.workspace_id, i.endpoint_id, e.name AS endpoint_name, i.name, \
     i.table_id, i.source_table, i.source_table_id, i.primary_key, i.source_column, \
     i.embedding_endpoint, i.embedding_dimension, i.sync_mode, i.creator, i.status, \
     i.indexed_rows, i.last_synced_snapshot, i.last_job_id, i.created_at";

#[derive(sqlx::FromRow)]
pub(super) struct IndexRow {
    id: Uuid,
    workspace_id: Uuid,
    endpoint_id: Uuid,
    endpoint_name: String,
    name: String,
    table_id: Uuid,
    source_table: String,
    source_table_id: Uuid,
    primary_key: String,
    source_column: String,
    embedding_endpoint: Option<String>,
    embedding_dimension: Option<i32>,
    sync_mode: String,
    creator: String,
    status: String,
    indexed_rows: i64,
    last_synced_snapshot: Option<i64>,
    last_job_id: Option<Uuid>,
    created_at: DateTime<Utc>,
}

impl TryFrom<IndexRow> for VectorIndex {
    type Error = AppError;

    fn try_from(r: IndexRow) -> AppResult<Self> {
        let dimension = r.embedding_dimension.map(i64::from);
        Ok(VectorIndex {
            id: r.id,
            workspace_id: r.workspace_id,
            endpoint_id: r.endpoint_id,
            endpoint_name: r.endpoint_name,
            name: r.name,
            table_id: r.table_id,
            source_table: r.source_table,
            source_table_id: r.source_table_id,
            primary_key: r.primary_key,
            source_column: r.source_column,
            embedding: EmbeddingSource::parse(r.embedding_endpoint.as_deref(), dimension)
                .map_err(corrupt)?,
            sync: SyncMode::parse(Some(&r.sync_mode)).map_err(corrupt)?,
            creator: r.creator,
            status: IndexStatus::parse(&r.status).map_err(corrupt)?,
            indexed_rows: r.indexed_rows,
            last_synced_snapshot: r.last_synced_snapshot,
            last_job_id: r.last_job_id,
            created_at: r.created_at,
        })
    }
}

pub(super) fn split(e: &EmbeddingSource) -> (Option<&str>, Option<i32>) {
    match e {
        EmbeddingSource::Endpoint(name) => (Some(name), None),
        EmbeddingSource::Vectors(d) => (None, i32::try_from(*d).ok()),
    }
}

impl PgUnitOfWork {
    pub(super) async fn endpoint_by_id_row(
        &mut self,
        id: Uuid,
    ) -> AppResult<Option<ServingEndpoint>> {
        let sql = format!("SELECT {ENDPOINT_COLS} FROM serving_endpoints WHERE id = $1");
        let row: Option<EndpointRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    pub(super) async fn vector_endpoint_where(
        &mut self,
        filter: &str,
        arg: (Option<Uuid>, Option<&str>),
    ) -> AppResult<Option<VectorEndpoint>> {
        let sql = format!(
            "SELECT id, workspace_id, name, creator, created_at FROM vector_search_endpoints \
             WHERE {filter}"
        );
        let q = sqlx::query_as::<_, (Uuid, Uuid, String, String, DateTime<Utc>)>(&sql);
        let q = match arg {
            (Some(id), _) => q.bind(id),
            (None, name) => q.bind(name.unwrap_or_default().to_string()),
        };
        let row = q.fetch_optional(&mut *self.tx).await.map_err(db_err)?;
        Ok(row.map(|r| VectorEndpoint {
            id: r.0,
            workspace_id: r.1,
            name: r.2,
            creator: r.3,
            created_at: r.4,
        }))
    }

    /// Add one ACL row of `table` (serving_endpoint_acl or
    /// vector_search_endpoint_acl); false when it existed.
    pub(super) async fn acl_put(
        &mut self,
        table: &str,
        id: Uuid,
        (principal, level, subject): (&str, &str, &str),
    ) -> AppResult<bool> {
        let sql = format!(
            "INSERT INTO {table} (account_id, workspace_id, endpoint_id, principal, level, subject) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING"
        );
        let done = sqlx::query(&sql)
            .bind(self.tenant.account_id)
            .bind(self.tenant.workspace_id)
            .bind(id)
            .bind(principal)
            .bind(level)
            .bind(subject)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    pub(super) async fn acl_delete(
        &mut self,
        table: &str,
        id: Uuid,
        (principal, level): (&str, &str),
    ) -> AppResult<bool> {
        let sql =
            format!("DELETE FROM {table} WHERE endpoint_id = $1 AND principal = $2 AND level = $3");
        let done = sqlx::query(&sql)
            .bind(id)
            .bind(principal)
            .bind(level)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }
}
