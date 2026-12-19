//! AiRepository: serving endpoints, usage, vector search endpoints and
//! indexes of the calling workspace, and the account's feature tables
//! (migration 0017; RLS scopes every statement).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use uuid::Uuid;

use super::ai_rows::{ENDPOINT_COLS, EndpointRow, INDEX_COLS, IndexRow, corrupt, split};
use super::{PgUnitOfWork, db_err};
use crate::domain::ai::{
    FeatureTable, ServingEndpoint, ServingLevel, UsageEvent, VectorEndpoint, VectorIndex,
    VectorLevel,
};
use crate::ports::AiRepository;
use crate::ports::ai::AclRow;
use lake_kernel::application::AppResult;
use lake_kernel::domain::DomainError;

type UsageRow = (
    Uuid,
    Uuid,
    String,
    Option<String>,
    DateTime<Utc>,
    i64,
    i64,
    i64,
    String,
);

impl PgUnitOfWork {
    async fn indexes_where(
        &mut self,
        filter: &str,
        arg: QueryArg<'_>,
    ) -> AppResult<Vec<VectorIndex>> {
        let sql = format!(
            "SELECT {INDEX_COLS} FROM vector_indexes i JOIN vector_search_endpoints e \
             ON e.id = i.endpoint_id WHERE {filter} ORDER BY i.name"
        );
        let q = sqlx::query_as::<_, IndexRow>(&sql);
        let q = match arg {
            QueryArg::Id(id) => q.bind(id),
            QueryArg::Text(t) => q.bind(t.to_string()),
            QueryArg::Nothing => q,
        };
        let rows = q.fetch_all(&mut *self.tx).await.map_err(db_err)?;
        rows.into_iter().map(VectorIndex::try_from).collect()
    }

    async fn acl_rows(
        &mut self,
        table: &str,
        id: Uuid,
    ) -> AppResult<Vec<(String, String, String)>> {
        let sql = format!(
            "SELECT principal, level, coalesce(subject, '') FROM {table} \
             WHERE endpoint_id = $1 ORDER BY principal, level"
        );
        sqlx::query_as(&sql)
            .bind(id)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)
    }
}

enum QueryArg<'a> {
    Id(Uuid),
    Text(&'a str),
    Nothing,
}

fn levels<L>(
    rows: Vec<(String, String, String)>,
    parse: fn(&str) -> Result<L, DomainError>,
) -> AppResult<Vec<AclRow<L>>> {
    rows.into_iter()
        .filter(|(_, _, s)| !s.is_empty())
        .map(|(p, l, s)| Ok((p, parse(&l).map_err(corrupt)?, s)))
        .collect()
}

#[async_trait]
impl AiRepository for PgUnitOfWork {
    async fn insert_endpoint(&mut self, e: &ServingEndpoint) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO serving_endpoints (id, account_id, workspace_id, name, state, config, \
             creator, created_at, updated_at, payload_table_id, traces_table_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(e.id)
        .bind(self.tenant.account_id)
        .bind(e.workspace_id)
        .bind(&e.name)
        .bind(e.state.as_str())
        .bind(Json(&e.config))
        .bind(&e.creator)
        .bind(e.created_at)
        .bind(e.updated_at)
        .bind(e.tables.payload)
        .bind(e.tables.traces)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn endpoint_by_name(&mut self, name: &str) -> AppResult<Option<ServingEndpoint>> {
        let sql = format!("SELECT {ENDPOINT_COLS} FROM serving_endpoints WHERE name = $1");
        let row: Option<EndpointRow> = sqlx::query_as(&sql)
            .bind(name)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn endpoints(&mut self) -> AppResult<Vec<ServingEndpoint>> {
        let sql = format!("SELECT {ENDPOINT_COLS} FROM serving_endpoints ORDER BY name");
        let rows: Vec<EndpointRow> = sqlx::query_as(&sql)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn update_endpoint(&mut self, e: &ServingEndpoint) -> AppResult<()> {
        sqlx::query(
            "UPDATE serving_endpoints SET state = $2, config = $3, updated_at = $4, \
             payload_table_id = $5, traces_table_id = $6 WHERE id = $1",
        )
        .bind(e.id)
        .bind(e.state.as_str())
        .bind(Json(&e.config))
        .bind(e.updated_at)
        .bind(e.tables.payload)
        .bind(e.tables.traces)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_endpoint(&mut self, id: Uuid) -> AppResult<bool> {
        let done = sqlx::query("DELETE FROM serving_endpoints WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn endpoint_by_id(&mut self, id: Uuid) -> AppResult<Option<ServingEndpoint>> {
        self.endpoint_by_id_row(id).await
    }

    async fn put_endpoint_acl(&mut self, id: Uuid, row: AclRow<ServingLevel>) -> AppResult<bool> {
        let (principal, level, subject) = row;
        self.acl_put(
            "serving_endpoint_acl",
            id,
            (&principal, level.name(), &subject),
        )
        .await
    }

    async fn remove_endpoint_acl(
        &mut self,
        id: Uuid,
        principal: &str,
        level: ServingLevel,
    ) -> AppResult<bool> {
        self.acl_delete("serving_endpoint_acl", id, (principal, level.name()))
            .await
    }

    async fn put_vector_acl(&mut self, id: Uuid, row: AclRow<VectorLevel>) -> AppResult<bool> {
        let (principal, level, subject) = row;
        self.acl_put(
            "vector_search_endpoint_acl",
            id,
            (&principal, level.name(), &subject),
        )
        .await
    }

    async fn remove_vector_acl(
        &mut self,
        id: Uuid,
        principal: &str,
        level: VectorLevel,
    ) -> AppResult<bool> {
        self.acl_delete("vector_search_endpoint_acl", id, (principal, level.name()))
            .await
    }

    async fn endpoint_acl(&mut self, id: Uuid) -> AppResult<Vec<AclRow<ServingLevel>>> {
        let rows = self.acl_rows("serving_endpoint_acl", id).await?;
        levels(rows, ServingLevel::parse)
    }

    async fn record_usage(&mut self, e: &UsageEvent) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO serving_endpoint_usage (account_id, workspace_id, endpoint_id, request_id, \
             principal, served_entity, at, input_tokens, output_tokens, latency_ms, status) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
             ON CONFLICT (endpoint_id, request_id) DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(e.endpoint_id)
        .bind(e.request_id)
        .bind(&e.principal)
        .bind(&e.served_entity)
        .bind(e.at)
        .bind(e.input_tokens)
        .bind(e.output_tokens)
        .bind(e.latency_ms)
        .bind(&e.status)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn usage(
        &mut self,
        endpoint: Uuid,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> AppResult<Vec<UsageEvent>> {
        let rows: Vec<UsageRow> = sqlx::query_as(
            "SELECT request_id, endpoint_id, principal, served_entity, at, input_tokens, \
             output_tokens, latency_ms, status FROM serving_endpoint_usage \
             WHERE endpoint_id = $1 AND at >= $2 AND at < $3 ORDER BY at",
        )
        .bind(endpoint)
        .bind(start)
        .bind(end)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| UsageEvent {
                request_id: r.0,
                endpoint_id: r.1,
                principal: r.2,
                served_entity: r.3,
                at: r.4,
                input_tokens: r.5,
                output_tokens: r.6,
                latency_ms: r.7,
                status: r.8,
            })
            .collect())
    }

    async fn insert_vector_endpoint(&mut self, e: &VectorEndpoint) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO vector_search_endpoints (id, account_id, workspace_id, name, creator, \
             created_at) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(e.id)
        .bind(self.tenant.account_id)
        .bind(e.workspace_id)
        .bind(&e.name)
        .bind(&e.creator)
        .bind(e.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn vector_endpoint_by_name(&mut self, name: &str) -> AppResult<Option<VectorEndpoint>> {
        self.vector_endpoint_where("name = $1", (None, Some(name)))
            .await
    }

    async fn vector_endpoint_by_id(&mut self, id: Uuid) -> AppResult<Option<VectorEndpoint>> {
        self.vector_endpoint_where("id = $1", (Some(id), None))
            .await
    }

    async fn vector_endpoints(&mut self) -> AppResult<Vec<(VectorEndpoint, i64)>> {
        let rows: Vec<(Uuid, Uuid, String, String, DateTime<Utc>, i64)> = sqlx::query_as(
            "SELECT e.id, e.workspace_id, e.name, e.creator, e.created_at, \
             (SELECT count(*) FROM vector_indexes i WHERE i.endpoint_id = e.id) \
             FROM vector_search_endpoints e ORDER BY e.name",
        )
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let e = VectorEndpoint {
                    id: r.0,
                    workspace_id: r.1,
                    name: r.2,
                    creator: r.3,
                    created_at: r.4,
                };
                (e, r.5)
            })
            .collect())
    }

    async fn delete_vector_endpoint(&mut self, id: Uuid) -> AppResult<bool> {
        let done = sqlx::query("DELETE FROM vector_search_endpoints WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn vector_endpoint_acl(&mut self, id: Uuid) -> AppResult<Vec<AclRow<VectorLevel>>> {
        let rows = self.acl_rows("vector_search_endpoint_acl", id).await?;
        levels(rows, VectorLevel::parse)
    }

    async fn insert_index(&mut self, i: &VectorIndex) -> AppResult<()> {
        let (endpoint, dimension) = split(&i.embedding);
        sqlx::query(
            "INSERT INTO vector_indexes (id, account_id, workspace_id, endpoint_id, name, table_id, \
             source_table, source_table_id, primary_key, source_column, embedding_endpoint, \
             embedding_dimension, sync_mode, creator, status, indexed_rows, last_synced_snapshot, \
             last_job_id, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, \
             $13, $14, $15, $16, $17, $18, $19)",
        )
        .bind(i.id)
        .bind(self.tenant.account_id)
        .bind(i.workspace_id)
        .bind(i.endpoint_id)
        .bind(&i.name)
        .bind(i.table_id)
        .bind(&i.source_table)
        .bind(i.source_table_id)
        .bind(&i.primary_key)
        .bind(&i.source_column)
        .bind(endpoint)
        .bind(dimension)
        .bind(i.sync.as_str())
        .bind(&i.creator)
        .bind(i.status.as_str())
        .bind(i.indexed_rows)
        .bind(i.last_synced_snapshot)
        .bind(i.last_job_id)
        .bind(i.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn index_by_name(&mut self, name: &str) -> AppResult<Option<VectorIndex>> {
        Ok(self
            .indexes_where("i.name = $1", QueryArg::Text(name))
            .await?
            .pop())
    }

    async fn index_by_id(&mut self, id: Uuid) -> AppResult<Option<VectorIndex>> {
        Ok(self
            .indexes_where("i.id = $1", QueryArg::Id(id))
            .await?
            .pop())
    }

    async fn indexes(&mut self) -> AppResult<Vec<VectorIndex>> {
        self.indexes_where("true", QueryArg::Nothing).await
    }

    async fn indexes_of(&mut self, endpoint: Uuid) -> AppResult<Vec<VectorIndex>> {
        self.indexes_where("i.endpoint_id = $1", QueryArg::Id(endpoint))
            .await
    }

    async fn update_index(&mut self, i: &VectorIndex) -> AppResult<()> {
        sqlx::query(
            "UPDATE vector_indexes SET status = $2, indexed_rows = $3, last_synced_snapshot = $4, \
             last_job_id = $5 WHERE id = $1",
        )
        .bind(i.id)
        .bind(i.status.as_str())
        .bind(i.indexed_rows)
        .bind(i.last_synced_snapshot)
        .bind(i.last_job_id)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_index(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM vector_indexes WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn insert_feature_table(&mut self, f: &FeatureTable) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO feature_tables (table_id, account_id, full_name, primary_keys, \
             timestamp_key, owner, comment) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(f.table_id)
        .bind(self.tenant.account_id)
        .bind(&f.full_name)
        .bind(&f.primary_keys)
        .bind(&f.timestamp_key)
        .bind(&f.owner)
        .bind(&f.comment)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn feature_tables(
        &mut self,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<FeatureTable>> {
        type Row = (
            Uuid,
            String,
            Vec<String>,
            Option<String>,
            String,
            Option<String>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT table_id, full_name, primary_keys, timestamp_key, owner, comment \
             FROM feature_tables WHERE ($1::text IS NULL OR full_name > $1) \
             ORDER BY full_name LIMIT $2",
        )
        .bind(after)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| FeatureTable {
                table_id: r.0,
                full_name: r.1,
                primary_keys: r.2,
                timestamp_key: r.3,
                owner: r.4,
                comment: r.5,
            })
            .collect())
    }
}
