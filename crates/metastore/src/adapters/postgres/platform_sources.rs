//! The usage rollup's later sources (managed storage, mart refreshes,
//! vector search endpoints), read as lake_scheduler across accounts
//! (migration 0031 grants the catalog tables and vector search endpoints
//! to it for SELECT only). PgUsageLedger calls these.

use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::ports::platform_ops::{CatalogStorage, MartRefresh, RunningObject};
use lake_kernel::application::AppResult;

/// Each managed table's size is its current snapshot's total-files-size
/// (Iceberg summary). A table with metadata but no current snapshot is
/// empty (0); one without metadata, or whose summary has no size, is
/// unknown. Only saas accounts: hybrid and byoc data sits in the
/// customer's cloud.
const CATALOG_STORAGE: &str = "WITH sized AS ( \
     SELECT s.catalog_id, \
       CASE WHEN t.metadata IS NULL THEN NULL \
            WHEN coalesce(t.metadata->>'current-snapshot-id', '-1') = '-1' THEN 0 \
            ELSE (SELECT CASE WHEN snap->'summary'->>'total-files-size' ~ '^[0-9]{1,18}$' \
                    THEN (snap->'summary'->>'total-files-size')::bigint END \
                  FROM jsonb_array_elements(CASE WHEN jsonb_typeof(t.metadata->'snapshots') = 'array' \
                    THEN t.metadata->'snapshots' ELSE '[]'::jsonb END) snap \
                  WHERE snap->>'snapshot-id' = t.metadata->>'current-snapshot-id' LIMIT 1) \
       END AS bytes \
     FROM tables t JOIN schemas s ON s.id = t.schema_id \
     WHERE t.table_type = 'MANAGED' AND t.state = 'active') \
   SELECT c.id, c.account_id, c.name, c.storage_root, \
     coalesce(sum(z.bytes), 0)::bigint, \
     count(z.bytes)::bigint, \
     (count(z.catalog_id) - count(z.bytes))::bigint \
   FROM catalogs c JOIN accounts a ON a.id = c.account_id AND a.deployment_mode = 'saas' \
   LEFT JOIN sized z ON z.catalog_id = c.id \
   GROUP BY c.id, c.account_id, c.name, c.storage_root";

const MART_REFRESHES: &str = "SELECT id, account_id, workspace_id, run_as, \
     coalesce(result->>'mart_id', payload->>'mart_id'), status, created_at, finished_at, \
     CASE WHEN jsonb_typeof(result->'elapsed_ms') = 'number' \
       THEN (result->>'elapsed_ms')::numeric::bigint END \
     FROM jobs WHERE kind = 'serve_copy' AND status IN ('succeeded', 'failed') \
     AND finished_at >= $1 AND finished_at < $2";

const VECTOR_ENDPOINTS: &str = "SELECT e.id, e.account_id, e.workspace_id, e.name, e.created_at, \
     (SELECT count(*) FROM vector_indexes i WHERE i.endpoint_id = e.id \
      AND i.status IN ('ONLINE', 'SYNCING'))::bigint \
     FROM vector_search_endpoints e";

pub(super) async fn catalog_storage(pool: &PgPool) -> AppResult<Vec<CatalogStorage>> {
    type Row = (Uuid, Uuid, String, String, i64, i64, i64);
    let rows: Vec<Row> = sqlx::query_as(CATALOG_STORAGE)
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(
            |(catalog_id, account_id, name, storage_root, bytes, tables, unknown_tables)| {
                CatalogStorage {
                    catalog_id,
                    account_id,
                    name,
                    storage_root,
                    bytes,
                    tables,
                    unknown_tables,
                }
            },
        )
        .collect())
}

pub(super) async fn mart_refreshes(
    pool: &PgPool,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> AppResult<Vec<MartRefresh>> {
    type Row = (
        Uuid,
        Uuid,
        Uuid,
        String,
        Option<String>,
        String,
        DateTime<Utc>,
        DateTime<Utc>,
        Option<i64>,
    );
    let rows: Vec<Row> = sqlx::query_as(MART_REFRESHES)
        .bind(from)
        .bind(to)
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|r| MartRefresh {
            job_id: r.0,
            account_id: r.1,
            workspace_id: r.2,
            run_as: r.3,
            mart_id: r.4,
            status: r.5,
            created_at: r.6,
            finished_at: r.7,
            elapsed_ms: r.8,
        })
        .collect())
}

pub(super) async fn vector_search_endpoints(pool: &PgPool) -> AppResult<Vec<(RunningObject, i64)>> {
    type Row = (Uuid, Uuid, Uuid, String, DateTime<Utc>, i64);
    let rows: Vec<Row> = sqlx::query_as(VECTOR_ENDPOINTS)
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(
            |(id, account_id, workspace_id, name, created_at, indexes)| {
                let endpoint = RunningObject {
                    id,
                    account_id,
                    workspace_id,
                    name,
                    size: String::new(),
                    running: true,
                    created_at,
                };
                (endpoint, indexes)
            },
        )
        .collect())
}
