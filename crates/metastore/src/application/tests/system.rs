//! The system catalog and the audit log over the fakes: the read-only rule,
//! grantable privileges, the reserved names, and the export cycle (queue,
//! claim rebuilt from the cursor range, completion moving the cursor).

use chrono::Duration;
use serde_json::{Value, json};

use super::super::audit::{AuditRecord, ListAuditEvents};
use super::super::jobs::SubmitJob;
use super::fakes::{Harness, harness};
use super::{create_table, int, seed};
use crate::domain::{JobKind, JobStatus};
use lake_catalog::application::bindings::UpdateCatalog;
use lake_catalog::application::catalogs::{CreateCatalog, CreateSchema};
use lake_catalog::application::iceberg::NamespacePath;
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_kernel::application::AppError;
use lake_kernel::domain::Tenant;

const SYSTEM: SecurableRef<'static> = SecurableRef {
    securable_type: "catalog",
    full_name: "system",
};

async fn with_system(h: &Harness) {
    seed(h).await;
    h.services
        .system
        .ensure_catalog(Tenant::dev())
        .await
        .unwrap();
}

fn denied<T: std::fmt::Debug>(r: Result<T, AppError>) {
    assert!(
        matches!(&r, Err(AppError::PermissionDenied(m)) if m.contains("read-only")),
        "{r:?}"
    );
}

fn grant(principal: &str, privilege: &str) -> Vec<RawChange> {
    vec![RawChange {
        principal: principal.into(),
        add: vec![privilege.into()],
        remove: vec![],
    }]
}

// covers("AC-SYS-02")
#[tokio::test]
async fn the_system_catalog_refuses_every_change_even_from_admins() {
    let h = harness();
    with_system(&h).await;
    // admin is account and metastore admin in the seed.
    let (admin, s) = (int("admin"), &h.services);
    let schema = CreateSchema {
        catalog_name: "system".into(),
        name: "mine".into(),
        ..Default::default()
    };
    denied(s.catalogs.create_schema(&admin, schema).await);
    let owner = UpdateCatalog {
        owner: Some("admin".into()),
        ..Default::default()
    };
    denied(s.bindings.update_catalog(&admin, "system", owner).await);
    let ns = NamespacePath {
        catalog: "system".into(),
        namespace: "access".into(),
    };
    let t = create_table("audit");
    denied(s.iceberg.create_table(&admin, &ns, t, false).await);
    denied(
        s.policies
            .set_row_filter(&admin, "system.access.audit", "true")
            .await,
    );
    // A second catalog named system is not a thing.
    let again = CreateCatalog {
        name: "SYSTEM".into(),
        ..Default::default()
    };
    let r = s.catalogs.create_catalog(&admin, again).await;
    assert!(matches!(r, Err(AppError::AlreadyExists(_))), "{r:?}");
    let c = s.catalogs.get_catalog(&admin, "system").await.unwrap();
    assert_eq!(c.audit.owner, "system");
}

// covers("AC-SYS-02")
#[tokio::test]
async fn only_grantable_privileges_go_on_the_system_catalog() {
    let h = harness();
    with_system(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    for privilege in ["CREATE SCHEMA", "MODIFY", "MANAGE", "ALL PRIVILEGES"] {
        let r = s
            .permissions
            .update(&admin, SYSTEM, grant("alice", privilege))
            .await;
        assert!(
            matches!(&r, Err(AppError::InvalidParameter(_))),
            "{privilege}: {r:?}"
        );
    }
    for privilege in ["USE CATALOG", "BROWSE", "EXTERNAL USE SCHEMA"] {
        let r = s
            .permissions
            .update(&admin, SYSTEM, grant("alice", privilege))
            .await;
        assert!(r.is_ok(), "{privilege}: {r:?}");
    }
}

// covers("AC-SYS-03")
#[tokio::test]
async fn the_principal_system_is_reserved_and_users_cannot_submit_exports() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let r = s
        .permissions
        .update(&admin, SYSTEM, grant("system", "USE CATALOG"))
        .await;
    assert!(r.is_err(), "{r:?}");
    let job = SubmitJob {
        kind: "system_export".into(),
        max_attempts: None,
        payload: json!({ "system_table": "access.audit", "from_cursor": 0, "to_cursor": 5 }),
    };
    let r = s.jobs.submit(&admin, job).await;
    assert!(matches!(r, Err(AppError::InvalidParameter(_))), "{r:?}");
}

fn record(principal: Option<&str>, action: &str, status: i32) -> AuditRecord {
    AuditRecord {
        account_id: Tenant::dev().account_id,
        principal: principal.map(String::from),
        service: "catalog".into(),
        action: action.into(),
        method: "GET".into(),
        path: "/api/x".into(),
        status_code: status,
        request_params: Some(json!({ "name": "c" })),
        ..Default::default()
    }
}

fn shift_clock(h: &Harness, secs: i64) {
    *h.clock.0.lock().unwrap() += Duration::seconds(secs);
}

fn export_job(h: &Harness, table: &str) -> crate::domain::Job {
    let mem = h.mem.lock().unwrap();
    let mut jobs = mem
        .jobs
        .iter()
        .filter(|j| j.kind == JobKind::SystemExport && j.payload["system_table"] == table);
    jobs.next_back().unwrap().clone()
}

#[tokio::test]
async fn an_export_ships_rows_past_the_cursor_and_moves_it_on_completion() {
    let h = harness();
    with_system(&h).await;
    let s = &h.services;
    s.audit
        .record(record(Some("alice"), "listCatalogs", 200))
        .await;
    s.audit
        .record(record(Some("system"), "getTable", 200))
        .await;
    s.audit.record(record(None, "unknown", 401)).await;
    assert_eq!(
        s.system.export_tick().await.unwrap(),
        0,
        "rows are too fresh"
    );
    shift_clock(&h, 60);
    assert_eq!(s.system.export_tick().await.unwrap(), 2);
    assert_eq!(
        s.system.export_tick().await.unwrap(),
        0,
        "one open job per table"
    );

    let job = export_job(&h, "access.audit");
    assert_eq!(
        (job.run_as.as_str(), job.owner.as_str()),
        ("system", "system")
    );
    let claim = s
        .scheduler
        .claim("agent-a", super::managed(), &job.id.to_string())
        .await
        .unwrap();
    let spec = claim.spec.unwrap();
    assert_eq!(spec.catalog, "system");
    let export = spec.system_export.unwrap();
    assert_eq!(export.table, "access.audit");
    assert_eq!(export.key_columns, vec!["event_id".to_string()]);
    let rows: Vec<Value> = serde_json::from_str(&export.rows_json).unwrap();
    assert_eq!(rows.len(), 2, "the principal system's own event stays out");
    assert!(rows.iter().all(|r| r["principal"] != "system"));
    assert!(rows[0]["request_params"].is_string());

    let job_id = job.id.to_string();
    assert!(
        s.scheduler
            .complete("agent-a", &job_id, 0, "{}")
            .await
            .unwrap()
    );
    let tables = s.system.list_tables(&int("admin")).await.unwrap();
    let audit = tables
        .iter()
        .find(|t| t.table.name == "access.audit")
        .unwrap();
    assert_eq!(audit.pending_rows, 0);
    assert!(audit.last_exported_at.is_some());
    assert_eq!(audit.last_job, Some((job.id, JobStatus::Succeeded)));
    let state = h.mem.lock().unwrap().system_exports.clone();
    assert_eq!(state[0].1, 3, "the cursor sits at the end of the range");
}

#[tokio::test]
async fn job_runs_leave_out_export_jobs() {
    let h = harness();
    with_system(&h).await;
    let s = &h.services;
    shift_clock(&h, 60);
    s.system.export_tick().await.unwrap();
    let job = export_job(&h, "lakeflow.job_runs");
    let claim = s
        .scheduler
        .claim("agent-a", super::managed(), &job.id.to_string())
        .await
        .unwrap();
    let rows: Vec<Value> =
        serde_json::from_str(&claim.spec.unwrap().system_export.unwrap().rows_json).unwrap();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|r| r["kind"] != "system_export"));
    assert!(rows.iter().all(|r| r["attempt"].is_i64()));
}

#[tokio::test]
async fn a_tampered_payload_cannot_change_what_the_claim_ships() {
    let h = harness();
    with_system(&h).await;
    let s = &h.services;
    s.audit
        .record(record(Some("alice"), "listCatalogs", 200))
        .await;
    shift_clock(&h, 60);
    s.system.export_tick().await.unwrap();
    let job = export_job(&h, "access.audit");
    {
        let mut mem = h.mem.lock().unwrap();
        let j = mem.jobs.iter_mut().find(|j| j.id == job.id).unwrap();
        j.payload["rows_json"] = json!("[{\"event_id\":\"forged\"}]");
        j.payload["columns"] = json!([["evil", "string"]]);
        j.payload["catalog"] = json!("c");
    }
    let claim = s
        .scheduler
        .claim("agent-a", super::managed(), &job.id.to_string())
        .await
        .unwrap();
    let spec = claim.spec.unwrap();
    assert_eq!(spec.catalog, "system");
    let export = spec.system_export.unwrap();
    assert!(!export.rows_json.contains("forged"));
    assert!(export.columns.iter().all(|(n, _)| n != "evil"));

    // An unknown table or an inverted range never runs.
    s.audit
        .record(record(Some("bob"), "listCatalogs", 200))
        .await;
    assert!(
        s.scheduler
            .complete("agent-a", &job.id.to_string(), 0, "{}")
            .await
            .unwrap()
    );
    shift_clock(&h, 60);
    s.system.export_tick().await.unwrap();
    let next = export_job(&h, "access.audit");
    {
        let mut mem = h.mem.lock().unwrap();
        let j = mem.jobs.iter_mut().find(|j| j.id == next.id).unwrap();
        j.payload["from_cursor"] = json!(5);
        j.payload["to_cursor"] = json!(1);
    }
    let claim = s
        .scheduler
        .claim("agent-a", super::managed(), &next.id.to_string())
        .await
        .unwrap();
    assert!(!claim.granted);
    assert_eq!(export_job(&h, "access.audit").status, JobStatus::Failed);
}

// covers("AC-AUDIT-03")
#[tokio::test]
async fn the_audit_listings_filter_and_page_newest_first() {
    let h = harness();
    seed(&h).await;
    let s = &h.services;
    for i in 0..5 {
        shift_clock(&h, 1);
        let status = if i % 2 == 0 { 200 } else { 403 };
        s.audit
            .record(record(Some("alice"), "getCatalog", status))
            .await;
    }
    s.audit
        .record(record(Some("bob"), "listCatalogs", 200))
        .await;
    let admin = int("admin");
    let req = |outcome: Option<&str>, token: Option<String>| ListAuditEvents {
        principal: Some("alice".into()),
        outcome: outcome.map(String::from),
        page: lake_kernel::application::PageRequest {
            max_results: Some(2),
            page_token: token,
        },
        ..Default::default()
    };
    let (first, token) = s.audit.list(&admin, req(None, None)).await.unwrap();
    assert_eq!(first.len(), 2);
    assert!(first[0].event_time > first[1].event_time);
    let (second, _) = s.audit.list(&admin, req(None, token)).await.unwrap();
    assert!(second[0].event_time < first[1].event_time);
    let (failed, _) = s
        .audit
        .list(&admin, req(Some("failure"), None))
        .await
        .unwrap();
    assert!(failed.iter().all(|e| e.status_code == 403));
    h.authz
        .denied
        .lock()
        .unwrap()
        .push("can_account_admin".into());
    let r = s.audit.list(&int("bob"), ListAuditEvents::default()).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
}
