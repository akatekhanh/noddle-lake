//! UsageLedger over platform.usage_records and platform.usage_rollups
//! (migration 0026). The rollup's sources - computes and their events,
//! jobs, serving-endpoint usage, database instances - are tenant tables only
//! lake_scheduler reads across accounts; the ledger itself is in schema
//! `platform`, which only lake_platform reaches (the tenant roles have no
//! grant on it).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use super::platform_sources;
use crate::domain::platform_ops::usage::{Meter, UsageFilter, UsageGroup, UsageRecord, UsageRow};
use crate::ports::platform_ops::{
    AiUsageHour, CatalogStorage, ComputeTimeline, MartRefresh, RunningObject, StreamIngestRun,
    UsageLedger,
};
use lake_kernel::application::{AppError, AppResult};

pub struct PgUsageLedger {
    /// lake_scheduler: the rollup's tenant sources.
    pool: PgPool,
    /// lake_platform: the ledger (see `connect_platform`).
    platform: PgPool,
}

impl PgUsageLedger {
    pub fn new(scheduler: PgPool, platform: PgPool) -> Self {
        PgUsageLedger {
            pool: scheduler,
            platform,
        }
    }
}

#[derive(sqlx::FromRow)]
struct TimelineRow {
    id: Uuid,
    account_id: Uuid,
    workspace_id: Uuid,
    engine: String,
    kind: String,
    size: Option<String>,
    run_mode: String,
    placement: String,
    owner: String,
    state_at_from: Option<String>,
    ats: Vec<DateTime<Utc>>,
    states: Vec<String>,
}

const TIMELINES: &str = "SELECT c.id, c.account_id, c.workspace_id, c.engine, c.kind, c.size, \
     c.run_mode, c.placement, c.owner, \
     (SELECT e.state FROM compute_events e WHERE e.compute_id = c.id AND e.at < $1 \
      ORDER BY e.at DESC, e.id DESC LIMIT 1) AS state_at_from, \
     coalesce((SELECT array_agg(e.at ORDER BY e.at, e.id) FROM compute_events e \
      WHERE e.compute_id = c.id AND e.at >= $1 AND e.at < $2), '{}') AS ats, \
     coalesce((SELECT array_agg(e.state ORDER BY e.at, e.id) FROM compute_events e \
      WHERE e.compute_id = c.id AND e.at >= $1 AND e.at < $2), '{}') AS states \
     FROM computes c WHERE EXISTS (SELECT 1 FROM compute_events e \
      WHERE e.compute_id = c.id AND e.at < $2)";

const STREAM_RUNS: &str = "SELECT id, account_id, workspace_id, run_as, finished_at, \
     CASE WHEN jsonb_typeof(result->'bytes') = 'number' THEN (result->>'bytes')::numeric::bigint ELSE 0 END, \
     CASE WHEN jsonb_typeof(result->'records') = 'number' THEN (result->>'records')::numeric::bigint ELSE 0 END \
     FROM jobs WHERE kind = 'stream_ingest' AND status = 'succeeded' \
     AND finished_at >= $1 AND finished_at < $2";

const AI_USAGE: &str = "SELECT u.account_id, u.workspace_id, u.endpoint_id, e.name, u.served_entity, \
     u.principal, date_trunc('hour', u.at AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AS hour, \
     sum(u.input_tokens)::bigint, sum(u.output_tokens)::bigint, count(*) \
     FROM serving_endpoint_usage u JOIN serving_endpoints e ON e.id = u.endpoint_id \
     WHERE u.at >= $1 AND u.at < $2 GROUP BY 1, 2, 3, 4, 5, 6, 7";

const INSTANCES: &str = "SELECT id, account_id, workspace_id, name, capacity, \
     state IN ('AVAILABLE', 'STARTING', 'STOPPING', 'PROVISIONING'), created_at \
     FROM database_instances";

/// Endpoints serving a model version on our compute (external models run
/// nothing of ours); the size is its first such entity's compute_size.
const ENDPOINTS: &str = "SELECT e.id, e.account_id, e.workspace_id, e.name, \
     coalesce(m.size, 'Small'), e.state = 'READY', e.created_at FROM serving_endpoints e \
     JOIN LATERAL (SELECT se->>'compute_size' AS size \
      FROM jsonb_array_elements(coalesce(e.config->'served_entities', '[]'::jsonb)) se \
      WHERE coalesce(jsonb_typeof(se->'external_model'), 'null') = 'null' LIMIT 1) m ON true";

type RunningRow = (Uuid, Uuid, Uuid, String, String, bool, DateTime<Utc>);

fn running(rows: Vec<RunningRow>) -> Vec<RunningObject> {
    rows.into_iter()
        .map(
            |(id, account_id, workspace_id, name, size, running, created_at)| RunningObject {
                id,
                account_id,
                workspace_id,
                name,
                size,
                running,
                created_at,
            },
        )
        .collect()
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    day: Option<DateTime<Utc>>,
    account_id: Option<Uuid>,
    workspace_id: Option<Uuid>,
    meter: String,
    product: Option<String>,
    compute_id: Option<Uuid>,
    quantity: f64,
    records: i64,
}

/// SELECT and GROUP BY of a summary: every group column, NULL when not grouped.
fn summary_sql(groups: &[UsageGroup]) -> String {
    let has = |g| groups.contains(&g);
    let cols = [
        (
            UsageGroup::Day,
            "date_trunc('day', usage_hour AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'",
            "NULL::timestamptz",
            "day",
        ),
        (
            UsageGroup::Account,
            "account_id",
            "NULL::uuid",
            "account_id",
        ),
        (
            UsageGroup::Workspace,
            "workspace_id",
            "NULL::uuid",
            "workspace_id",
        ),
        (UsageGroup::Meter, "meter", "meter", "meter"),
        (UsageGroup::Product, "product", "NULL::text", "product"),
        (
            UsageGroup::Compute,
            "compute_id",
            "NULL::uuid",
            "compute_id",
        ),
    ];
    let mut select = Vec::new();
    let mut group = Vec::new();
    for (g, expr, none, alias) in cols {
        if has(g) || g == UsageGroup::Meter {
            select.push(format!("{expr} AS {alias}"));
            group.push(expr);
        } else {
            select.push(format!("{none} AS {alias}"));
        }
    }
    format!(
        "SELECT {}, sum(quantity)::double precision AS quantity, count(*) AS records \
         FROM platform.usage_records WHERE usage_hour >= $1 AND usage_hour < $2 \
         AND ($3::uuid IS NULL OR account_id = $3) AND ($4::uuid IS NULL OR workspace_id = $4) \
         AND ($5::text IS NULL OR meter = $5) GROUP BY {} ORDER BY 1, 2, 3, 4 LIMIT 5000",
        select.join(", "),
        group.join(", ")
    )
}

#[async_trait]
impl UsageLedger for PgUsageLedger {
    async fn rolled_until(&self, source: &str) -> AppResult<Option<DateTime<Utc>>> {
        let row: Option<(DateTime<Utc>,)> =
            sqlx::query_as("SELECT rolled_until FROM platform.usage_rollups WHERE source = $1")
                .bind(source)
                .fetch_optional(&self.platform)
                .await
                .map_err(db_err)?;
        Ok(row.map(|(t,)| t))
    }

    async fn compute_timelines(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<ComputeTimeline>> {
        let rows: Vec<TimelineRow> = sqlx::query_as(TIMELINES)
            .bind(from)
            .bind(to)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| ComputeTimeline {
                compute_id: r.id,
                account_id: r.account_id,
                workspace_id: r.workspace_id,
                engine: r.engine,
                kind: r.kind,
                size: r.size,
                run_mode: r.run_mode,
                placement: r.placement,
                owner: r.owner,
                running_at_from: r.state_at_from.as_deref() == Some("running"),
                changes: r
                    .ats
                    .into_iter()
                    .zip(r.states)
                    .map(|(at, s)| (at, s == "running"))
                    .collect(),
            })
            .collect())
    }

    async fn stream_ingest_runs(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<StreamIngestRun>> {
        let rows: Vec<(Uuid, Uuid, Uuid, String, DateTime<Utc>, i64, i64)> =
            sqlx::query_as(STREAM_RUNS)
                .bind(from)
                .bind(to)
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(
                |(job_id, account_id, workspace_id, run_as, finished_at, bytes, records)| {
                    StreamIngestRun {
                        job_id,
                        account_id,
                        workspace_id,
                        run_as,
                        finished_at,
                        bytes,
                        records,
                    }
                },
            )
            .collect())
    }

    async fn ai_usage(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<AiUsageHour>> {
        type Row = (
            Uuid,
            Uuid,
            Uuid,
            String,
            Option<String>,
            String,
            DateTime<Utc>,
            i64,
            i64,
            i64,
        );
        let rows: Vec<Row> = sqlx::query_as(AI_USAGE)
            .bind(from)
            .bind(to)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| AiUsageHour {
                account_id: r.0,
                workspace_id: r.1,
                endpoint_id: r.2,
                endpoint: r.3,
                served_entity: r.4,
                principal: r.5,
                hour: r.6,
                input_tokens: r.7,
                output_tokens: r.8,
                requests: r.9,
            })
            .collect())
    }

    async fn database_instances(&self) -> AppResult<Vec<RunningObject>> {
        let rows = sqlx::query_as(INSTANCES)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(running(rows))
    }

    async fn serving_endpoints(&self) -> AppResult<Vec<RunningObject>> {
        let rows = sqlx::query_as(ENDPOINTS)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(running(rows))
    }

    async fn catalog_storage(&self) -> AppResult<Vec<CatalogStorage>> {
        platform_sources::catalog_storage(&self.pool).await
    }

    async fn mart_refreshes(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<MartRefresh>> {
        platform_sources::mart_refreshes(&self.pool, from, to).await
    }

    async fn vector_search_endpoints(&self) -> AppResult<Vec<(RunningObject, i64)>> {
        platform_sources::vector_search_endpoints(&self.pool).await
    }

    async fn commit(
        &self,
        source: &str,
        records: &[UsageRecord],
        until: DateTime<Utc>,
    ) -> AppResult<u64> {
        let mut tx = self.platform.begin().await.map_err(db_err)?;
        let mut inserted = 0;
        for r in records {
            let done = sqlx::query(
                "INSERT INTO platform.usage_records (id, usage_hour, account_id, workspace_id, meter, unit, \
                 quantity, product, compute_id, job_id, run_as, keys, tags, source) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) \
                 ON CONFLICT (id) DO NOTHING",
            )
            .bind(r.id)
            .bind(r.usage_hour)
            .bind(r.account_id)
            .bind(r.workspace_id)
            .bind(r.meter.as_str())
            .bind(r.meter.unit())
            .bind(r.quantity)
            .bind(r.meter.product().map(|p| p.as_str()))
            .bind(r.compute_id)
            .bind(r.job_id)
            .bind(r.run_as.as_deref())
            .bind(Value::Object(r.keys.clone()))
            .bind(Value::Object(r.tags.clone()))
            .bind(r.source.as_str())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
            inserted += done.rows_affected();
        }
        sqlx::query(
            "INSERT INTO platform.usage_rollups AS r (source, rolled_until, updated_at) VALUES ($1, $2, now()) \
             ON CONFLICT (source) DO UPDATE SET rolled_until = greatest(r.rolled_until, \
             excluded.rolled_until), updated_at = now()",
        )
        .bind(source)
        .bind(until)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(inserted)
    }

    async fn summary(
        &self,
        filter: &UsageFilter,
        groups: &[UsageGroup],
    ) -> AppResult<Vec<UsageRow>> {
        let rows: Vec<SummaryRow> = sqlx::query_as(&summary_sql(groups))
            .bind(filter.start)
            .bind(filter.end)
            .bind(filter.account_id)
            .bind(filter.workspace_id)
            .bind(filter.meter.map(Meter::as_str))
            .fetch_all(&self.platform)
            .await
            .map_err(db_err)?;
        rows.into_iter()
            .map(|r| {
                Ok(UsageRow {
                    day: r.day,
                    account_id: r.account_id,
                    workspace_id: r.workspace_id,
                    meter: Meter::parse(&r.meter)
                        .map_err(|e| AppError::internal(format!("stored usage meter: {e}")))?,
                    product: r.product,
                    compute_id: r.compute_id,
                    quantity: r.quantity,
                    records: r.records,
                })
            })
            .collect()
    }
}
