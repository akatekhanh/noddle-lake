//! The source rows of a system.billing.usage export (phase 11): the usage
//! records of the export job's own account in its cursor range, read from
//! platform.usage_records as lake_platform. The caller takes the account
//! from the job's row (as lake_scheduler), never from its payload.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::domain::platform_ops::usage::{Meter, UsageRecord, UsageSource};
use crate::domain::system_export::BilledUsage;
use crate::domain::{ExportRange, SourceRows};
use lake_kernel::application::{AppError, AppResult};

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    recorded_at: DateTime<Utc>,
    usage_hour: DateTime<Utc>,
    account_id: Uuid,
    workspace_id: Option<Uuid>,
    meter: String,
    quantity: f64,
    compute_id: Option<Uuid>,
    job_id: Option<Uuid>,
    run_as: Option<String>,
    keys: Value,
    tags: Value,
    source: String,
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn source_of(raw: &str) -> UsageSource {
    match raw {
        "query_gateway" => UsageSource::QueryGateway,
        "ai_gateway" => UsageSource::AiGateway,
        "platform" => UsageSource::Platform,
        "byoc" => UsageSource::Byoc,
        _ => UsageSource::Agent,
    }
}

pub(super) async fn usage_rows(
    pool: &PgPool,
    account: Uuid,
    r: &ExportRange,
    n: usize,
) -> AppResult<SourceRows> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, recorded_at, usage_hour, account_id, workspace_id, meter, quantity, \
         compute_id, job_id, run_as, keys, tags, source FROM platform.usage_records \
         WHERE account_id = $1 \
         AND seq > $2 AND seq <= $3 ORDER BY seq LIMIT $4",
    )
    .bind(account)
    .bind(r.from)
    .bind(r.to)
    .bind(i64::try_from(n).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let records = rows
        .into_iter()
        .map(|row| {
            let meter = Meter::parse(&row.meter)
                .map_err(|e| AppError::internal(format!("stored usage meter: {e}")))?;
            Ok(BilledUsage {
                recorded_at: row.recorded_at,
                record: UsageRecord {
                    id: row.id,
                    usage_hour: row.usage_hour,
                    account_id: row.account_id,
                    workspace_id: row.workspace_id,
                    meter,
                    quantity: row.quantity,
                    compute_id: row.compute_id,
                    job_id: row.job_id,
                    run_as: row.run_as,
                    keys: object(row.keys),
                    tags: object(row.tags),
                    source: source_of(&row.source),
                },
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok(SourceRows::BillingUsage(records))
}
