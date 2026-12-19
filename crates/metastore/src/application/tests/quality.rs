//! Quality monitors (business-spec quality_monitors, phase 17) over the
//! in-memory fakes, and their recording driver.

use chrono::Duration;
use iceberg::spec::{NestedField, PrimitiveType, Schema as IcebergSchema, Type};
use serde_json::{Value, json};

use super::fakes::{Harness, harness};
use super::{create_table, int, ns, seed_lake};
use crate::domain::JobStatus;
use crate::domain::quality::{RefreshState, RefreshTrigger};
use lake_catalog::application::catalogs::CreateSchema;
use lake_catalog::domain::Privilege;
use lake_catalog::domain::monitor::MonitorDefinition;
use lake_kernel::application::AppError;
use lake_kernel::domain::Principal;

const EVENTS: &str = "c.s.events";

fn definition(extra: Value) -> MonitorDefinition {
    let mut v = json!({
        "output_schema_name": "out",
        "time_series": {"timestamp_col": "ts", "granularities": ["1 day"]},
        "slicing_exprs": ["color"],
    });
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    serde_json::from_value(v).unwrap()
}

/// The lake, schema c.out and table c.s.events (ts, amount, color).
async fn seed_events(h: &Harness) {
    seed_lake(h).await;
    let admin = int("admin");
    let out = CreateSchema {
        catalog_name: "c".into(),
        name: "out".into(),
        ..Default::default()
    };
    h.services
        .catalogs
        .create_schema(&admin, out)
        .await
        .unwrap();
    let mut req = create_table("events");
    req.schema = IcebergSchema::builder()
        .with_fields(vec![
            NestedField::optional(1, "ts", Type::Primitive(PrimitiveType::Timestamptz)).into(),
            NestedField::optional(2, "amount", Type::Primitive(PrimitiveType::Double)).into(),
            NestedField::optional(3, "color", Type::Primitive(PrimitiveType::String)).into(),
        ])
        .build()
        .unwrap();
    h.services
        .iceberg
        .create_table(&admin, &ns(), req, false)
        .await
        .unwrap();
}

fn object_id(h: &Harness, kind: &str, name: &str) -> String {
    let mem = h.mem.lock().unwrap();
    let id = match kind {
        "table" => mem.tables.iter().find(|t| t.name == name).map(|t| t.id),
        _ => mem.schemas.iter().find(|s| s.name == name).map(|s| s.id),
    };
    format!("{kind}:{}", id.unwrap())
}

fn deny(h: &Harness, privilege: Privilege, kind: &str, name: &str) {
    let relation = privilege.check_relation().unwrap();
    let on = (relation, object_id(h, kind, name));
    h.authz.denied_on.lock().unwrap().push(on);
}

fn allow_all(h: &Harness) {
    h.authz.denied_on.lock().unwrap().clear();
}

fn denied<T: std::fmt::Debug>(r: Result<T, AppError>) {
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
}

/// Mark every job of `ids` with `status` (as an agent would report).
fn finish_jobs(h: &Harness, ids: &[uuid::Uuid], status: JobStatus) {
    let mut mem = h.mem.lock().unwrap();
    for j in mem.jobs.iter_mut().filter(|j| ids.contains(&j.id)) {
        j.status = status;
        if status == JobStatus::Failed {
            j.error = Some("Binder Error: column amount not found".into());
        }
    }
}

// covers("AC-AI17-21")
#[tokio::test]
async fn creating_needs_manage_and_create_table_and_owns_the_metric_tables() {
    let h = harness();
    seed_events(&h).await;
    let s = &h.services.quality;
    let bob = int("bob");

    deny(&h, Privilege::Manage, "table", "events");
    denied(s.create(&bob, EVENTS, definition(json!({}))).await);
    allow_all(&h);
    deny(&h, Privilege::CreateTable, "schema", "out");
    denied(s.create(&bob, EVENTS, definition(json!({}))).await);
    allow_all(&h);

    let v = s.create(&bob, EVENTS, definition(json!({}))).await.unwrap();
    assert_eq!(v.monitor.owner, "bob");
    assert_eq!(v.profile_table_name, "c.out.events_profile_metrics");
    assert_eq!(v.drift_table_name, "c.out.events_drift_metrics");
    assert_eq!(v.monitored.len(), 3);
    {
        let mem = h.mem.lock().unwrap();
        let metric = mem
            .tables
            .iter()
            .find(|t| t.name == "events_profile_metrics")
            .unwrap();
        assert_eq!(metric.audit.owner, "bob");
        assert_eq!(metric.schema_name, "out");
    }
    let again = s.create(&bob, EVENTS, definition(json!({}))).await;
    assert!(
        matches!(again, Err(AppError::AlreadyExists(_))),
        "{again:?}"
    );
    // Deleted and created again, it adopts its metric tables.
    s.delete(&bob, EVENTS).await.unwrap();
    s.create(&bob, EVENTS, definition(json!({}))).await.unwrap();
}

// covers("AC-AI17-21")
#[tokio::test]
async fn an_invalid_definition_is_refused_naming_the_field() {
    let h = harness();
    seed_events(&h).await;
    let s = &h.services.quality;
    let admin = int("admin");
    for (extra, expected) in [
        (
            json!({"slicing_exprs": ["sum(amount)"]}),
            "slicing_exprs[0]",
        ),
        (
            json!({"time_series": {"timestamp_col": "amount", "granularities": ["1 day"]}}),
            "time_series.timestamp_col",
        ),
        (
            json!({"baseline_table_name": "other.s.t"}),
            "baseline_table_name",
        ),
        (
            json!({"output_schema_name": ""}),
            "output_schema_name is required",
        ),
        (json!({"schedule": {"cron": "not a cron"}}), "schedule.cron"),
    ] {
        let e = s
            .create(&admin, EVENTS, definition(extra.clone()))
            .await
            .unwrap_err();
        assert!(
            matches!(e, AppError::InvalidParameter(_)) && e.to_string().contains(expected),
            "{extra}: {e:?}"
        );
    }
    let view = s.create(&admin, "c.s.t", definition(json!({}))).await;
    assert!(
        matches!(view, Err(AppError::InvalidParameter(_))),
        "t has no ts: {view:?}"
    );
}

// covers("AC-AI17-22")
#[tokio::test]
async fn refreshes_queue_sql_jobs_run_as_the_owner_one_at_a_time() {
    let h = harness();
    seed_events(&h).await;
    let s = &h.services.quality;
    let (bob, carol) = (int("bob"), int("carol"));
    s.create(&bob, EVENTS, definition(json!({}))).await.unwrap();

    deny(&h, Privilege::Manage, "table", "events");
    denied(s.run_refresh(&carol, EVENTS).await);
    denied(s.update(&carol, EVENTS, definition(json!({}))).await);
    denied(s.delete(&carol, EVENTS).await);
    allow_all(&h);
    deny(&h, Privilege::ReadMetadata, "table", "events");
    denied(s.get(&carol, EVENTS).await);
    denied(s.list_refreshes(&carol, EVENTS).await);
    allow_all(&h);

    let r = s.run_refresh(&carol, EVENTS).await.unwrap();
    assert_eq!(
        (r.state, r.trigger),
        (RefreshState::Pending, RefreshTrigger::Manual)
    );
    let ids = r.job_ids();
    assert_eq!(ids.len(), 2);
    {
        let mem = h.mem.lock().unwrap();
        for (id, table) in ids
            .iter()
            .zip(["events_profile_metrics", "events_drift_metrics"])
        {
            let job = mem.jobs.iter().find(|j| j.id == *id).unwrap();
            assert_eq!((job.owner.as_str(), job.run_as.as_str()), ("carol", "bob"));
            let sql = job.payload["sql"].as_str().unwrap();
            assert!(
                sql.starts_with(&format!("MERGE INTO \"lake\".\"out\".\"{table}\"")),
                "{sql}"
            );
            assert_eq!(job.payload["catalog"], "c");
        }
    }
    let busy = s.run_refresh(&carol, EVENTS).await;
    assert!(
        matches!(busy, Err(AppError::FailedPrecondition(_))),
        "{busy:?}"
    );

    finish_jobs(&h, &ids, JobStatus::Succeeded);
    let listed = s.list_refreshes(&carol, EVENTS).await.unwrap();
    assert_eq!(listed[0].state, RefreshState::Succeeded);
    let next = s.run_refresh(&carol, EVENTS).await.unwrap();
    finish_jobs(&h, &next.job_ids()[..1], JobStatus::Failed);
    let listed = s.list_refreshes(&carol, EVENTS).await.unwrap();
    assert_eq!(listed[0].state, RefreshState::Failed);
    assert!(listed[0].error.as_deref().unwrap().contains("Binder Error"));
    assert_eq!(
        s.get(&carol, EVENTS)
            .await
            .unwrap()
            .latest_refresh
            .unwrap()
            .id,
        next.id
    );
}

// covers("AC-AI17-22")
#[tokio::test]
async fn updates_keep_the_output_schema_and_deletes_keep_the_metric_tables() {
    let h = harness();
    seed_events(&h).await;
    let s = &h.services.quality;
    let admin = int("admin");
    s.create(&admin, EVENTS, definition(json!({})))
        .await
        .unwrap();
    let moved = definition(json!({"output_schema_name": "s"}));
    let e = s.update(&admin, EVENTS, moved).await.unwrap_err();
    assert!(e.to_string().contains("fixed at creation"), "{e}");
    let mut changed = definition(json!({"slicing_exprs": []}));
    changed.output_schema_name = None;
    let v = s.update(&admin, EVENTS, changed).await.unwrap();
    assert!(v.monitor.definition.slicing_exprs.is_empty());
    assert_eq!(
        v.monitor.definition.output_schema_name.as_deref(),
        Some("out")
    );
    s.delete(&admin, EVENTS).await.unwrap();
    assert!(matches!(
        s.get(&admin, EVENTS).await,
        Err(AppError::NotFound(..))
    ));
    assert!(
        h.mem
            .lock()
            .unwrap()
            .tables
            .iter()
            .any(|t| t.name == "events_drift_metrics")
    );
}

// covers("AC-AI17-24")
#[tokio::test]
async fn scheduled_monitors_refresh_at_their_slot_unless_one_is_active() {
    let h = harness();
    seed_events(&h).await;
    let s = &h.services.quality;
    let bob = int("bob");
    let hourly = json!({"schedule": {"cron": "0 * * * *", "timezone": "UTC"}});
    let v = s.create(&bob, EVENTS, definition(hourly)).await.unwrap();
    let slot = v.monitor.next_refresh_at.unwrap();
    assert!(slot > h.clock.0.lock().unwrap().to_owned());

    assert_eq!(s.tick().await.unwrap().fired, 0, "not due yet");
    *h.clock.0.lock().unwrap() = slot + Duration::seconds(1);
    assert_eq!(s.tick().await.unwrap().fired, 1);
    let refreshes = s.list_refreshes(&bob, EVENTS).await.unwrap();
    assert_eq!(refreshes[0].trigger, RefreshTrigger::Schedule);
    let after = s
        .get(&bob, EVENTS)
        .await
        .unwrap()
        .monitor
        .next_refresh_at
        .unwrap();
    assert_eq!(after, slot + Duration::hours(1));

    // The next slot finds the refresh still active: skipped, slot moved on.
    *h.clock.0.lock().unwrap() = after + Duration::seconds(1);
    assert_eq!(s.tick().await.unwrap().fired, 0);
    assert_eq!(s.list_refreshes(&bob, EVENTS).await.unwrap().len(), 1);
    // The tick settles it once its jobs end.
    finish_jobs(&h, &refreshes[0].job_ids(), JobStatus::Succeeded);
    assert_eq!(s.tick().await.unwrap().settled, 1);
    assert_eq!(
        s.list_refreshes(&bob, EVENTS).await.unwrap()[0].state,
        RefreshState::Succeeded
    );

    let paused = json!({"schedule": {"cron": "0 * * * *", "paused": true}});
    let mut def = definition(paused);
    def.output_schema_name = None;
    let v = s.update(&bob, EVENTS, def).await.unwrap();
    assert_eq!(v.monitor.next_refresh_at, None);
}

/// Monitor on c.s.events by admin; the recording forgets its checks.
async fn ensure_monitor(h: &Harness) {
    let s = &h.services.quality;
    let admin = int("admin");
    if s.get(&admin, EVENTS).await.is_err() {
        if !h
            .mem
            .lock()
            .unwrap()
            .tables
            .iter()
            .any(|t| t.name == "events")
        {
            let mut req = create_table("events");
            req.schema = IcebergSchema::builder()
                .with_fields(vec![
                    NestedField::optional(1, "ts", Type::Primitive(PrimitiveType::Timestamp))
                        .into(),
                    NestedField::optional(2, "amount", Type::Primitive(PrimitiveType::Double))
                        .into(),
                ])
                .build()
                .unwrap();
            h.services
                .iceberg
                .create_table(&admin, &ns(), req, false)
                .await
                .unwrap();
        }
        let mut def = definition(json!({"slicing_exprs": []}));
        def.output_schema_name = Some("s".into());
        s.create(&admin, EVENTS, def).await.unwrap();
    }
    h.authz.take();
}

/// The recording driver of the quality monitor operations.
pub(super) async fn drive_quality(
    h: &Harness,
    op: &str,
    p: &Principal,
) -> Option<Result<(), AppError>> {
    if !op.contains("QualityMonitor") {
        return None;
    }
    ensure_monitor(h).await;
    let s = &h.services.quality;
    let mut def = definition(json!({"slicing_exprs": []}));
    def.output_schema_name = Some("s".into());
    Some(match op {
        "getQualityMonitor" => s.get(p, EVENTS).await.map(drop),
        "createQualityMonitor" => {
            s.delete(&int("admin"), EVENTS).await.unwrap();
            h.authz.take();
            s.create(p, EVENTS, def).await.map(drop)
        }
        "updateQualityMonitor" => s.update(p, EVENTS, def).await.map(drop),
        "deleteQualityMonitor" => s.delete(p, EVENTS).await,
        "listQualityMonitorRefreshes" => s.list_refreshes(p, EVENTS).await.map(drop),
        "runQualityMonitorRefresh" => {
            let r = s.run_refresh(p, EVENTS).await;
            if let Ok(r) = &r {
                let mut mem = h.mem.lock().unwrap();
                for j in mem.jobs.iter_mut().filter(|j| r.job_ids().contains(&j.id)) {
                    j.status = JobStatus::Succeeded;
                }
            }
            r.map(drop)
        }
        _ => return None,
    })
}

/// The quality operations on their own through the recording guard (the
/// full sweep is recording::every_operation_makes_exactly_its_declared_checks).
// covers("AC-AI17-22")
#[tokio::test]
async fn quality_operations_make_exactly_their_declared_checks() {
    let h = harness();
    seed_lake(&h).await;
    let p = super::ext("eve");
    for (op, declared) in crate::application::quality::QUALITY_OPERATION_CHECKS {
        h.authz.take();
        let outcome = drive_quality(&h, op, &p).await.expect("a driver");
        outcome.unwrap_or_else(|e| panic!("{op}: {e:?}"));
        let calls = super::recording::without_gate(op, h.authz.take());
        super::recording::assert_declared(op, declared, &calls);
    }
}
