//! Metering (platform_operations.metering, ADR-034's default): a periodic
//! rollup derives hourly usage records from what the control plane already
//! holds - compute state timelines, stream_ingest job results, the AI
//! gateway's reported usage, database instances and serving endpoints -
//! into the idempotent ledger, and the platform and account consoles read
//! it summed by day, account, workspace, meter, product or compute.
//!
//! Exactly once: a record's id is derived from what it measures (meter,
//! object, hour, split), the ledger ignores a repeated id, and a source's
//! mark moves in the same transaction as its records. Only hours that
//! ended at least LAG_MINUTES ago are rolled up.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::super::Core;
use super::staff::guard;
use super::usage_sources;
use crate::domain::platform_ops::usage::{
    HourRun, Meter, UsageFilter, UsageGroup, UsageRecord, UsageRow, UsageSource, capacity_units,
    compute_nu, day_of, hour_of, hours, record_id, running_by_hour, size_multiplier, warehouse_nu,
};
use crate::ports::platform_ops::{ComputeTimeline, RunningObject};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// An hour is rolled up once it ended this long ago.
pub const LAG_MINUTES: i64 = 5;
/// How far back a source's first rollup starts.
pub const BACKFILL_HOURS: i64 = 24;
/// Most hours one pass rolls up per source.
pub const MAX_HOURS_PER_PASS: i64 = 24 * 7;
/// Default summary window.
pub const DEFAULT_DAYS: i64 = 30;

const SOURCES: [&str; 7] = [
    "compute",
    "stream_ingest",
    "ai_tokens",
    "oltp",
    "serving_endpoint",
    "serving",
    "vector_search",
];

/// A usage summary request (getPlatformUsage, getAccountUsage).
#[derive(Clone, Debug, Default)]
pub struct UsageQuery {
    /// Epoch ms, inclusive; default 30 days before end_time.
    pub start_time: Option<i64>,
    /// Epoch ms, exclusive; default now.
    pub end_time: Option<i64>,
    /// Comma-separated: day, account, workspace, meter, product, compute.
    pub group_by: Option<String>,
    pub account_id: Option<String>,
    pub workspace_id: Option<String>,
    pub meter: Option<String>,
}

fn uuid_param(raw: Option<&str>, name: &str) -> AppResult<Option<Uuid>> {
    raw.filter(|s| !s.is_empty())
        .map(|s| {
            Uuid::parse_str(s).map_err(|_| {
                AppError::invalid(format!("INVALID_PARAMETER_VALUE: {name} must be a uuid"))
            })
        })
        .transpose()
}

fn millis(raw: Option<i64>, name: &str) -> AppResult<Option<DateTime<Utc>>> {
    raw.map(|ms| {
        DateTime::from_timestamp_millis(ms).ok_or_else(|| {
            AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: {name} is not a valid epoch ms"
            ))
        })
    })
    .transpose()
}

pub(super) fn keys(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

pub(super) fn base(
    meter: Meter,
    id: Uuid,
    hour: DateTime<Utc>,
    account: Uuid,
    workspace: Uuid,
) -> UsageRecord {
    UsageRecord {
        id,
        usage_hour: hour,
        account_id: account,
        workspace_id: Some(workspace),
        meter,
        quantity: 0.0,
        compute_id: None,
        job_id: None,
        run_as: None,
        keys: Map::new(),
        tags: Map::new(),
        source: UsageSource::Agent,
    }
}

/// Compute and warehouse records of one timeline.
fn compute_records(
    t: &ComputeTimeline,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Vec<UsageRecord> {
    let warehouse = t.kind == "sql_warehouse";
    let meter = if warehouse {
        Meter::SqlWarehouse
    } else {
        Meter::Compute
    };
    let size = t.size.as_deref();
    running_by_hour(t.running_at_from, &t.changes, from, to)
        .into_iter()
        .map(|run: HourRun| {
            let id = record_id(&[
                meter.as_str(),
                &t.compute_id.to_string(),
                &run.hour.to_rfc3339(),
            ]);
            let mut r = base(meter, id, run.hour, t.account_id, t.workspace_id);
            r.quantity = if warehouse {
                warehouse_nu(&run, size, &t.engine, &t.placement)
            } else {
                compute_nu(run.seconds, size, &t.engine, &t.placement)
            };
            r.compute_id = Some(t.compute_id);
            r.keys = keys(vec![
                ("engine", json!(t.engine)),
                ("kind", json!(t.kind)),
                ("size", json!(t.size)),
                ("run_mode", json!(t.run_mode)),
                ("placement", json!(t.placement)),
                ("running_seconds", json!(run.seconds)),
                ("starts", json!(run.starts)),
            ]);
            r
        })
        .collect()
}

/// Running-time records of objects with no timeline (their current state
/// counts for every hour of the window after their creation).
pub(super) fn sampled_records(
    meter: Meter,
    objects: &[RunningObject],
    (from, to): (DateTime<Utc>, DateTime<Utc>),
    units: fn(&str) -> f64,
) -> Vec<UsageRecord> {
    let mut out = Vec::new();
    for o in objects.iter().filter(|o| o.running) {
        for h in hours(from, to) {
            let start = h.max(o.created_at);
            let end = h + Duration::hours(1);
            if start >= end {
                continue;
            }
            let seconds = (end - start).num_seconds() as f64;
            let id = record_id(&[meter.as_str(), &o.id.to_string(), &h.to_rfc3339()]);
            let mut r = base(meter, id, h, o.account_id, o.workspace_id);
            r.quantity = seconds / 3600.0 * units(&o.size);
            r.keys = keys(vec![
                ("object", json!(o.name)),
                ("object_id", json!(o.id.to_string())),
                ("size", json!(o.size)),
                ("running_seconds", json!(seconds)),
                ("sampled", json!(true)),
            ]);
            out.push(r);
        }
    }
    out
}

#[derive(Clone)]
pub struct UsageService {
    core: Arc<Core>,
}

impl UsageService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        UsageService { core }
    }

    /// One rollup pass over every source; returns how many records were new.
    pub async fn rollup(&self) -> AppResult<u64> {
        let until = hour_of(self.core.now() - Duration::minutes(LAG_MINUTES));
        let ledger = &self.core.deps.platform.usage;
        let mut total = 0;
        for source in SOURCES {
            let from = ledger
                .rolled_until(source)
                .await?
                .unwrap_or(until - Duration::hours(BACKFILL_HOURS));
            if from >= until {
                continue;
            }
            let to = until.min(from + Duration::hours(MAX_HOURS_PER_PASS));
            let records = self.records(source, from, to).await?;
            total += ledger.commit(source, &records, to).await?;
        }
        total += self.storage_snapshot(until).await?;
        Ok(total)
    }

    /// managed_storage: one snapshot per UTC day of what the metastore
    /// knows now (a past day cannot be measured, so a missed day stays
    /// missing); the mark moves to the next day.
    async fn storage_snapshot(&self, until: DateTime<Utc>) -> AppResult<u64> {
        let ledger = &self.core.deps.platform.usage;
        let day = day_of(until);
        if ledger
            .rolled_until(usage_sources::STORAGE)
            .await?
            .is_some_and(|mark| mark > day)
        {
            return Ok(0);
        }
        let catalogs = ledger.catalog_storage().await?;
        let bucket = &self.core.deps.settings.bucket;
        let records = usage_sources::storage_records(&catalogs, day, bucket);
        ledger
            .commit(usage_sources::STORAGE, &records, day + Duration::days(1))
            .await
    }

    async fn records(
        &self,
        source: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<UsageRecord>> {
        let ledger = &self.core.deps.platform.usage;
        Ok(match source {
            "compute" => ledger
                .compute_timelines(from, to)
                .await?
                .iter()
                .flat_map(|t| compute_records(t, from, to))
                .collect(),
            "stream_ingest" => ledger
                .stream_ingest_runs(from, to)
                .await?
                .into_iter()
                .map(|run| {
                    let meter = Meter::StreamingIngest;
                    let id = record_id(&[meter.as_str(), &run.job_id.to_string()]);
                    let hour = hour_of(run.finished_at);
                    let mut r = base(meter, id, hour, run.account_id, run.workspace_id);
                    r.quantity = run.bytes.max(0) as f64 / 1e9;
                    r.job_id = Some(run.job_id);
                    r.run_as = Some(run.run_as);
                    r.keys = keys(vec![
                        ("bytes", json!(run.bytes)),
                        ("records", json!(run.records)),
                    ]);
                    r
                })
                .collect(),
            "ai_tokens" => self.ai_records(from, to).await?,
            "oltp" => {
                let objects = ledger.database_instances().await?;
                sampled_records(Meter::Oltp, &objects, (from, to), capacity_units)
            }
            "serving" => usage_sources::mart_records(&ledger.mart_refreshes(from, to).await?),
            "vector_search" => {
                usage_sources::vector_records(&ledger.vector_search_endpoints().await?, (from, to))
            }
            "serving_endpoint" => {
                let objects = ledger.serving_endpoints().await?;
                sampled_records(Meter::ServingEndpoint, &objects, (from, to), |s| {
                    size_multiplier(Some(s))
                })
            }
            _ => Vec::new(),
        })
    }

    async fn ai_records(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> AppResult<Vec<UsageRecord>> {
        let rows = self.core.deps.platform.usage.ai_usage(from, to).await?;
        let meter = Meter::AiTokens;
        let mut out = Vec::new();
        for u in rows {
            for (direction, tokens) in [("input", u.input_tokens), ("output", u.output_tokens)] {
                if tokens <= 0 {
                    continue;
                }
                let id = record_id(&[
                    meter.as_str(),
                    &u.endpoint_id.to_string(),
                    &u.principal,
                    &u.hour.to_rfc3339(),
                    direction,
                ]);
                let mut r = base(meter, id, u.hour, u.account_id, u.workspace_id);
                r.quantity = tokens as f64 / 1e6;
                r.run_as = Some(u.principal.clone());
                r.source = UsageSource::AiGateway;
                r.keys = keys(vec![
                    ("endpoint", json!(u.endpoint)),
                    ("served_entity", json!(u.served_entity)),
                    ("direction", json!(direction)),
                    ("tokens", json!(tokens)),
                    ("requests", json!(u.requests)),
                ]);
                out.push(r);
            }
        }
        Ok(out)
    }

    fn filter(&self, q: &UsageQuery, account: Option<Uuid>) -> AppResult<UsageFilter> {
        let end = millis(q.end_time, "end_time")?.unwrap_or_else(|| self.core.now());
        let start = millis(q.start_time, "start_time")?
            .unwrap_or_else(|| end - Duration::days(DEFAULT_DAYS));
        let meter = q
            .meter
            .as_deref()
            .filter(|m| !m.is_empty())
            .map(Meter::parse)
            .transpose()?;
        Ok(UsageFilter {
            start,
            end,
            account_id: account,
            workspace_id: uuid_param(q.workspace_id.as_deref(), "workspace_id")?,
            meter,
        }
        .checked()?)
    }

    /// getPlatformUsage: every account's usage (or one account's), summed.
    pub async fn platform(
        &self,
        caller: &str,
        q: &UsageQuery,
    ) -> AppResult<(UsageFilter, Vec<UsageRow>)> {
        guard(&self.core, "getPlatformUsage", caller)?;
        let account = uuid_param(q.account_id.as_deref(), "account_id")?;
        let filter = self.filter(q, account)?;
        let groups = UsageGroup::parse_list(q.group_by.as_deref())?;
        let rows = self
            .core
            .deps
            .platform
            .usage
            .summary(&filter, &groups)
            .await?;
        Ok((filter, rows))
    }

    /// getAccountUsage: the calling account's own usage, never another's.
    pub async fn account(
        &self,
        p: &Principal,
        q: &UsageQuery,
    ) -> AppResult<(UsageFilter, Vec<UsageRow>)> {
        let g = self.core.guard("getAccountUsage", p).await?;
        let account = p.tenant.account_id;
        g.check("check account ACCOUNT_ADMIN", AuthzKind::Account, account)
            .await?;
        let filter = self.filter(q, Some(account))?;
        let groups: Vec<UsageGroup> = UsageGroup::parse_list(q.group_by.as_deref())?
            .into_iter()
            .filter(|g| *g != UsageGroup::Account)
            .collect();
        let rows = self
            .core
            .deps
            .platform
            .usage
            .summary(&filter, &groups)
            .await?;
        Ok((filter, rows))
    }

    /// runUsageRollup: a pass now (PLATFORM_ADMIN), recorded as a staff action.
    pub async fn run_now(&self, caller: &str) -> AppResult<u64> {
        let roles = guard(&self.core, "runUsageRollup", caller)?;
        let n = self.rollup().await?;
        let change = super::staff::Change {
            after: Some(json!({ "records": n })),
            ..Default::default()
        };
        super::staff::record(&self.core, (caller, &roles), "runUsageRollup", change).await?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warehouse_timelines_bill_per_hour_with_stable_ids() {
        let from = hour_of(DateTime::from_timestamp(1_765_000_000, 0).unwrap());
        let t = ComputeTimeline {
            compute_id: Uuid::from_u128(1),
            account_id: Uuid::from_u128(2),
            workspace_id: Uuid::from_u128(3),
            engine: "duckdb".into(),
            kind: "sql_warehouse".into(),
            size: Some("Small".into()),
            run_mode: "managed".into(),
            placement: "classic".into(),
            owner: "alice".into(),
            running_at_from: true,
            changes: vec![(from + Duration::minutes(30), false)],
        };
        let a = compute_records(&t, from, from + Duration::hours(2));
        let b = compute_records(&t, from, from + Duration::hours(2));
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].id, b[0].id);
        assert_eq!(a[0].meter, Meter::SqlWarehouse);
        assert!((a[0].quantity - 0.5 * 4.0).abs() < 1e-9);
    }
}
