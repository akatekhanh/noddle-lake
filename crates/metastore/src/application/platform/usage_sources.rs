//! Records of the meters that had no source in the first rollup
//! (platform_operations.metering): managed_storage from a daily snapshot of
//! what the metastore knows, serving from mart refresh runs and
//! vector_search from endpoint hours. Same rules as the other sources: a
//! deterministic id per measured thing (the ledger ignores a repeated one)
//! and the raw measures in `keys`, so the record can be re-rated.

use chrono::{DateTime, Utc};
use serde_json::json;

use super::usage::{base, keys, sampled_records};
use crate::domain::platform_ops::usage::{
    Meter, UsageRecord, UsageSource, hour_of, on_platform_bucket, record_id, storage_gb_month,
};
use crate::ports::platform_ops::{CatalogStorage, MartRefresh, RunningObject};

/// The managed_storage snapshot's rollup mark.
pub(super) const STORAGE: &str = "managed_storage";

/// A refresh with no reported run time counts from queued to finished, at
/// most this long (the queue wait is not serving-engine time).
const MAX_UNMEASURED_SECONDS: f64 = 3600.0;

/// One record per catalog on the platform's bucket holding bytes, for the
/// UTC day `day`. A catalog whose tables have no recorded size adds
/// nothing (its unknown tables are counted in the keys of a sized one, and
/// a catalog with none sized is skipped).
pub(super) fn storage_records(
    catalogs: &[CatalogStorage],
    day: DateTime<Utc>,
    bucket: &str,
) -> Vec<UsageRecord> {
    let meter = Meter::ManagedStorage;
    catalogs
        .iter()
        .filter(|c| c.bytes > 0 && on_platform_bucket(&c.storage_root, bucket))
        .map(|c| {
            let id = record_id(&[meter.as_str(), &c.catalog_id.to_string(), &day.to_rfc3339()]);
            let mut r = base(meter, id, day, c.account_id, uuid::Uuid::nil());
            r.workspace_id = None;
            r.source = UsageSource::Platform;
            r.quantity = storage_gb_month(c.bytes, day);
            r.keys = keys(vec![
                ("catalog", json!(c.name)),
                ("catalog_id", json!(c.catalog_id.to_string())),
                ("bytes", json!(c.bytes)),
                ("tables", json!(c.tables)),
                ("unknown_size_tables", json!(c.unknown_tables)),
                ("snapshot", json!("daily")),
            ]);
            r
        })
        .collect()
}

/// One serving record per finished mart refresh, in its finishing hour.
pub(super) fn mart_records(runs: &[MartRefresh]) -> Vec<UsageRecord> {
    let meter = Meter::Serving;
    runs.iter()
        .map(|run| {
            let (seconds, measure) = match run.elapsed_ms {
                Some(ms) => (ms.max(0) as f64 / 1000.0, "elapsed"),
                None => (
                    ((run.finished_at - run.created_at).num_milliseconds().max(0) as f64 / 1000.0)
                        .min(MAX_UNMEASURED_SECONDS),
                    "queued_to_finished",
                ),
            };
            let seconds = seconds.max(1.0);
            let id = record_id(&[meter.as_str(), &run.job_id.to_string()]);
            let hour = hour_of(run.finished_at);
            let mut r = base(meter, id, hour, run.account_id, run.workspace_id);
            // Interim: one NU per hour of serving-engine work (ADR-034).
            r.quantity = seconds / 3600.0;
            r.job_id = Some(run.job_id);
            r.run_as = Some(run.run_as.clone());
            r.keys = keys(vec![
                ("mart_id", json!(run.mart_id)),
                ("status", json!(run.status)),
                ("running_seconds", json!(seconds)),
                ("measure", json!(measure)),
            ]);
            r
        })
        .collect()
}

/// Endpoint hours of vector search endpoints; each record keeps how many
/// indexes the endpoint hosted (online or syncing) when it was taken.
pub(super) fn vector_records(
    endpoints: &[(RunningObject, i64)],
    window: (DateTime<Utc>, DateTime<Utc>),
) -> Vec<UsageRecord> {
    let objects: Vec<RunningObject> = endpoints.iter().map(|(o, _)| o.clone()).collect();
    // Interim: one NU per endpoint hour, whatever it hosts (ADR-034).
    let mut records = sampled_records(Meter::VectorSearch, &objects, window, |_| 1.0);
    for r in &mut records {
        let id = r
            .keys
            .get("object_id")
            .and_then(|v| v.as_str())
            .map(String::from);
        let indexes = endpoints
            .iter()
            .find(|(o, _)| Some(o.id.to_string()) == id)
            .map_or(0, |(_, n)| *n);
        r.keys.insert("indexes".into(), json!(indexes));
        r.keys.remove("size");
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use uuid::Uuid;

    fn at(rfc: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc)
            .unwrap()
            .with_timezone(&Utc)
    }

    // covers("AC-BILL-01")
    #[test]
    fn storage_snapshots_are_daily_per_catalog_on_our_bucket() {
        let day = at("2026-12-10T00:00:00Z");
        let catalog = |id: u128, root: &str, bytes: i64| CatalogStorage {
            catalog_id: Uuid::from_u128(id),
            account_id: Uuid::from_u128(9),
            name: format!("c{id}"),
            storage_root: root.into(),
            bytes,
            tables: 2,
            unknown_tables: 1,
        };
        let catalogs = [
            catalog(1, "s3://lake/metastore/m/", 31_000_000_000),
            catalog(2, "s3://customer/data/", 5_000_000_000),
            catalog(3, "s3://lake/metastore/n/", 0),
        ];
        let a = storage_records(&catalogs, day, "lake");
        assert_eq!(a.len(), 1);
        assert!((a[0].quantity - 1.0).abs() < 1e-9);
        assert_eq!(a[0].workspace_id, None);
        assert_eq!(a[0].keys["unknown_size_tables"], json!(1));
        assert_eq!(a[0].id, storage_records(&catalogs, day, "lake")[0].id);
        let next = storage_records(&catalogs, day + Duration::days(1), "lake");
        assert_ne!(a[0].id, next[0].id);
    }

    #[test]
    fn mart_refreshes_bill_their_run_time_once() {
        let created = at("2026-12-10T10:00:00Z");
        let run = |elapsed_ms| MartRefresh {
            job_id: Uuid::from_u128(1),
            account_id: Uuid::from_u128(2),
            workspace_id: Uuid::from_u128(3),
            run_as: "ada".into(),
            mart_id: Some("m".into()),
            status: "succeeded".into(),
            created_at: created,
            finished_at: created + Duration::hours(3),
            elapsed_ms,
        };
        let measured = mart_records(&[run(Some(90_000))]);
        assert!((measured[0].quantity - 90.0 / 3600.0).abs() < 1e-9);
        assert_eq!(measured[0].usage_hour, at("2026-12-10T13:00:00Z"));
        let unmeasured = mart_records(&[run(None)]);
        assert!((unmeasured[0].quantity - 1.0).abs() < 1e-9);
        assert_eq!(measured[0].id, unmeasured[0].id);
    }

    #[test]
    fn vector_endpoints_bill_hours_and_keep_their_index_count() {
        let from = at("2026-12-10T10:00:00Z");
        let endpoint = RunningObject {
            id: Uuid::from_u128(5),
            account_id: Uuid::from_u128(2),
            workspace_id: Uuid::from_u128(3),
            name: "vs".into(),
            size: String::new(),
            running: true,
            created_at: from + Duration::minutes(30),
        };
        let r = vector_records(&[(endpoint, 3)], (from, from + Duration::hours(2)));
        assert_eq!(r.len(), 2);
        assert!((r[0].quantity - 0.5).abs() < 1e-9);
        assert_eq!(r[1].keys["indexes"], json!(3));
        assert_eq!(r[0].meter, Meter::VectorSearch);
    }
}
