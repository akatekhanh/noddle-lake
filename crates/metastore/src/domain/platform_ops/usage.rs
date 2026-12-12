//! Metering (platform_operations.metering): meters, usage records keyed by
//! a deterministic id (a repeated record is ignored, so usage counts
//! exactly once), hourly buckets, and the conversions from running time to
//! NU. The NU factors here are the interim defaults until price books exist
//! (ADR-034); every record keeps its raw keys (running seconds, size,
//! engine) so it can be re-rated.

use chrono::{DateTime, Datelike, Duration, DurationRound, NaiveDate, Utc};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::invalid;
use crate::domain::Product;
use lake_kernel::domain::DomainError;

/// platform_operations.metering.meters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Meter {
    Compute,
    SqlWarehouse,
    Serving,
    Oltp,
    StreamingIngest,
    AiTokens,
    ServingEndpoint,
    VectorSearch,
    ManagedStorage,
    Egress,
}

impl Meter {
    pub const ALL: [Meter; 10] = [
        Meter::Compute,
        Meter::SqlWarehouse,
        Meter::Serving,
        Meter::Oltp,
        Meter::StreamingIngest,
        Meter::AiTokens,
        Meter::ServingEndpoint,
        Meter::VectorSearch,
        Meter::ManagedStorage,
        Meter::Egress,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Meter::Compute => "compute",
            Meter::SqlWarehouse => "sql_warehouse",
            Meter::Serving => "serving",
            Meter::Oltp => "oltp",
            Meter::StreamingIngest => "streaming_ingest",
            Meter::AiTokens => "ai_tokens",
            Meter::ServingEndpoint => "serving_endpoint",
            Meter::VectorSearch => "vector_search",
            Meter::ManagedStorage => "managed_storage",
            Meter::Egress => "egress",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        Meter::ALL
            .into_iter()
            .find(|m| m.as_str() == raw)
            .ok_or_else(|| invalid(format!("{raw:?} is not a meter")))
    }

    pub fn unit(self) -> &'static str {
        match self {
            Meter::StreamingIngest | Meter::Egress => "GB",
            Meter::AiTokens => "1M tokens",
            Meter::ManagedStorage => "GB-month",
            _ => "NU",
        }
    }

    /// The product a meter's usage belongs to; None for shared meters.
    pub fn product(self) -> Option<Product> {
        match self {
            Meter::AiTokens | Meter::ServingEndpoint | Meter::VectorSearch => Some(Product::Ai),
            Meter::SqlWarehouse | Meter::Serving | Meter::Oltp | Meter::StreamingIngest => {
                Some(Product::Lakehouse)
            }
            Meter::Compute | Meter::ManagedStorage | Meter::Egress => None,
        }
    }
}

/// Which component reported the usage (metering.meters[].source).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageSource {
    Agent,
    QueryGateway,
    AiGateway,
    Platform,
    Byoc,
}

impl UsageSource {
    pub fn as_str(self) -> &'static str {
        match self {
            UsageSource::Agent => "agent",
            UsageSource::QueryGateway => "query_gateway",
            UsageSource::AiGateway => "ai_gateway",
            UsageSource::Platform => "platform",
            UsageSource::Byoc => "byoc",
        }
    }
}

/// One usage record of the ledger.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRecord {
    /// Deterministic (`record_id`): the same usage always has the same id.
    pub id: Uuid,
    pub usage_hour: DateTime<Utc>,
    pub account_id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub meter: Meter,
    pub quantity: f64,
    pub compute_id: Option<Uuid>,
    pub job_id: Option<Uuid>,
    pub run_as: Option<String>,
    /// The meter keys and raw measures (running_seconds, bytes...).
    pub keys: Map<String, Value>,
    pub tags: Map<String, Value>,
    pub source: UsageSource,
}

/// A stable record id from the parts that identify one usage: the meter,
/// the object, the hour and whatever else splits it (a direction, a
/// principal). SHA-256, first 16 bytes, as a version-8 UUID.
pub fn record_id(parts: &[&str]) -> Uuid {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    let digest = h.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

/// The start of the hour `t` falls in.
pub fn hour_of(t: DateTime<Utc>) -> DateTime<Utc> {
    t.duration_trunc(Duration::hours(1)).unwrap_or(t)
}

/// The hour starts in `[from, to)`, `from` rounded down.
pub fn hours(from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let mut out = Vec::new();
    let mut h = hour_of(from);
    while h < to {
        out.push(h);
        h += Duration::hours(1);
    }
    out
}

/// Running time of one hour of a timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HourRun {
    pub hour: DateTime<Utc>,
    pub seconds: f64,
    /// Times the object went to running inside this hour.
    pub starts: u32,
}

/// Running seconds per hour of `[from, to)` from a state timeline: whether
/// the object was running at `from`, then its changes in time order. Hours
/// without running time are left out.
pub fn running_by_hour(
    running_at_from: bool,
    changes: &[(DateTime<Utc>, bool)],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Vec<HourRun> {
    let mut intervals: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();
    let mut starts: Vec<DateTime<Utc>> = Vec::new();
    let mut since = running_at_from.then_some(from);
    for (at, running) in changes.iter().filter(|(at, _)| *at >= from && *at < to) {
        match (since, running) {
            (None, true) => {
                since = Some(*at);
                starts.push(*at);
            }
            (Some(s), false) => {
                intervals.push((s, *at));
                since = None;
            }
            _ => {}
        }
    }
    if let Some(s) = since {
        intervals.push((s, to));
    }
    hours(from, to)
        .into_iter()
        .filter_map(|h| {
            let end = h + Duration::hours(1);
            let seconds: f64 = intervals
                .iter()
                .map(|(a, b)| {
                    let (a, b) = ((*a).max(h), (*b).min(end));
                    (b - a).num_milliseconds().max(0) as f64 / 1000.0
                })
                .sum();
            let n = starts.iter().filter(|s| **s >= h && **s < end).count();
            (seconds > 0.0).then_some(HourRun {
                hour: h,
                seconds,
                starts: u32::try_from(n).unwrap_or(u32::MAX),
            })
        })
        .collect()
}

/// Interim size multiplier (NU per hour of one worker): 2X-Small is 1,
/// each size up doubles. Unknown or absent sizes (attached engines) count 1.
pub fn size_multiplier(size: Option<&str>) -> f64 {
    match size {
        Some("X-Small") => 2.0,
        Some("Small") => 4.0,
        Some("Medium") => 8.0,
        Some("Large") => 16.0,
        _ => 1.0,
    }
}

/// Interim engine factor; DuckDB is the reference.
pub fn engine_factor(engine: &str) -> f64 {
    match engine {
        "spark" | "trino" => 1.5,
        _ => 1.0,
    }
}

/// Interim serverless factor.
pub fn placement_factor(placement: &str) -> f64 {
    if placement == "serverless" { 1.2 } else { 1.0 }
}

/// NU of a job pool's running time: hours x size x engine x serverless.
pub fn compute_nu(seconds: f64, size: Option<&str>, engine: &str, placement: &str) -> f64 {
    seconds / 3600.0 * size_multiplier(size) * engine_factor(engine) * placement_factor(placement)
}

/// NU of a warehouse's running time, per second with a one-minute minimum
/// per start (metering.meters[sql_warehouse]).
pub fn warehouse_nu(run: &HourRun, size: Option<&str>, engine: &str, placement: &str) -> f64 {
    let billed = run.seconds.max(60.0 * f64::from(run.starts));
    compute_nu(billed, size, engine, placement)
}

/// Capacity units of a database instance size (CU_1 .. CU_8).
pub fn capacity_units(capacity: &str) -> f64 {
    capacity
        .strip_prefix("CU_")
        .and_then(|n| n.parse::<f64>().ok())
        .unwrap_or(1.0)
}

/// The start of the UTC day `t` falls in.
pub fn day_of(t: DateTime<Utc>) -> DateTime<Utc> {
    t.duration_trunc(Duration::days(1)).unwrap_or(t)
}

/// Days in the month of `t` (UTC).
pub fn days_in_month(t: DateTime<Utc>) -> u32 {
    let (y, m) = (t.year(), t.month());
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    match (
        NaiveDate::from_ymd_opt(y, m, 1),
        NaiveDate::from_ymd_opt(ny, nm, 1),
    ) {
        (Some(a), Some(b)) => u32::try_from((b - a).num_days()).unwrap_or(30),
        _ => 30,
    }
}

/// GB-month of `bytes` held through one day (managed_storage is a daily
/// snapshot: a month of snapshots sums to the average GB held that month).
pub fn storage_gb_month(bytes: i64, day: DateTime<Utc>) -> f64 {
    bytes.max(0) as f64 / 1e9 / f64::from(days_in_month(day))
}

/// Whether a storage root is on the platform's own bucket (managed storage
/// is metered there only; external locations are the customer's).
pub fn on_platform_bucket(root: &str, bucket: &str) -> bool {
    root.strip_prefix("s3://")
        .and_then(|r| r.strip_prefix(bucket))
        .is_some_and(|rest| rest.starts_with('/'))
}

/// How usage is grouped in a summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UsageGroup {
    Day,
    Account,
    Workspace,
    Meter,
    Product,
    Compute,
}

impl UsageGroup {
    pub const ALL: [UsageGroup; 6] = [
        UsageGroup::Day,
        UsageGroup::Account,
        UsageGroup::Workspace,
        UsageGroup::Meter,
        UsageGroup::Product,
        UsageGroup::Compute,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            UsageGroup::Day => "day",
            UsageGroup::Account => "account",
            UsageGroup::Workspace => "workspace",
            UsageGroup::Meter => "meter",
            UsageGroup::Product => "product",
            UsageGroup::Compute => "compute",
        }
    }

    /// A comma-separated group_by; the meter is always a group (units differ).
    pub fn parse_list(raw: Option<&str>) -> Result<Vec<UsageGroup>, DomainError> {
        let mut out = vec![UsageGroup::Meter];
        for part in raw.unwrap_or("day").split(',').map(str::trim) {
            if part.is_empty() {
                continue;
            }
            let g = UsageGroup::ALL
                .into_iter()
                .find(|g| g.as_str() == part)
                .ok_or_else(|| invalid(format!("group_by {part:?} is not one of day, account, workspace, meter, product, compute")))?;
            out.push(g);
        }
        out.sort();
        out.dedup();
        Ok(out)
    }
}

/// The filter of a usage summary: `[start, end)` and optionally one account.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageFilter {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub account_id: Option<Uuid>,
    pub workspace_id: Option<Uuid>,
    pub meter: Option<Meter>,
}

/// The longest window one summary covers.
pub const MAX_SUMMARY_DAYS: i64 = 400;

impl UsageFilter {
    pub fn checked(self) -> Result<Self, DomainError> {
        if self.end <= self.start {
            return Err(invalid("end_time must be after start_time"));
        }
        if self.end - self.start > Duration::days(MAX_SUMMARY_DAYS) {
            return Err(invalid(format!(
                "a usage summary covers at most {MAX_SUMMARY_DAYS} days"
            )));
        }
        Ok(self)
    }
}

/// One row of a usage summary: the group's values (None when not grouped
/// by it) and the summed quantity in the meter's unit.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRow {
    pub day: Option<DateTime<Utc>>,
    pub account_id: Option<Uuid>,
    pub workspace_id: Option<Uuid>,
    pub meter: Meter,
    pub product: Option<String>,
    pub compute_id: Option<Uuid>,
    pub quantity: f64,
    pub records: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: i64, m: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_765_000_800 + h * 3600 + m * 60, 0).unwrap()
    }

    #[test]
    fn record_ids_are_stable_and_distinct() {
        assert_eq!(record_id(&["a", "b"]), record_id(&["a", "b"]));
        assert_ne!(record_id(&["a", "b"]), record_id(&["ab", ""]));
        assert_eq!(record_id(&["x"]).get_version_num(), 8);
    }

    #[test]
    fn running_time_splits_by_hour_and_counts_starts() {
        let from = hour_of(at(0, 0));
        let to = from + Duration::hours(3);
        let changes = [
            (from + Duration::minutes(30), true),
            (from + Duration::minutes(90), false),
            (from + Duration::minutes(150), true),
        ];
        let runs = running_by_hour(false, &changes, from, to);
        assert_eq!(runs.len(), 3);
        assert_eq!((runs[0].seconds, runs[0].starts), (1800.0, 1));
        assert_eq!((runs[1].seconds, runs[1].starts), (1800.0, 0));
        assert_eq!((runs[2].seconds, runs[2].starts), (1800.0, 1));
        let all = running_by_hour(true, &[], from, to);
        assert_eq!(all.iter().map(|r| r.seconds).sum::<f64>(), 3.0 * 3600.0);
    }

    #[test]
    fn warehouses_bill_a_minute_per_start() {
        let run = HourRun {
            hour: at(0, 0),
            seconds: 10.0,
            starts: 2,
        };
        let nu = warehouse_nu(&run, Some("2X-Small"), "duckdb", "classic");
        assert!((nu - 120.0 / 3600.0).abs() < 1e-9);
        assert_eq!(capacity_units("CU_4"), 4.0);
    }

    #[test]
    fn storage_is_a_daily_share_of_a_month() {
        let feb = DateTime::parse_from_rfc3339("2026-02-10T05:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(days_in_month(feb), 28);
        assert_eq!(day_of(feb).to_rfc3339(), "2026-02-10T00:00:00+00:00");
        assert!((storage_gb_month(28_000_000_000, feb) - 1.0).abs() < 1e-9);
        assert!(on_platform_bucket("s3://lake/metastore/x/", "lake"));
        assert!(!on_platform_bucket("s3://lakehouse/x/", "lake"));
        assert!(!on_platform_bucket("s3://other/lake/", "lake"));
    }

    #[test]
    fn groups_always_include_the_meter() {
        let g = UsageGroup::parse_list(Some("day,workspace")).unwrap();
        assert_eq!(
            g,
            vec![UsageGroup::Day, UsageGroup::Workspace, UsageGroup::Meter]
        );
        assert!(UsageGroup::parse_list(Some("tag")).is_err());
    }
}
