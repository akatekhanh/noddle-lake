//! Phase 8 over the fakes: query history visibility, stopping and starting
//! database instances, backups, and the query gateway's sessions.

use chrono::Duration;
use uuid::Uuid;

use super::super::compute::CreateCompute;
use super::super::gateway::TokenCaller;
use super::super::oltp::SetInstanceState;
use super::fakes::{Harness, harness};
use super::{int, seed};
use crate::domain::compute::ComputeState;
use crate::domain::insights::{HistoryFilter, QueryHistoryEntry};
use crate::domain::{InstanceState, JobStatus};
use lake_kernel::application::AppError;
use lake_kernel::domain::principal::principal_id;
use lake_kernel::domain::{Principal, Tenant};

/// Drivers for the recording test (P-AUTHZ-02).
pub(super) async fn drive_daily(
    h: &Harness,
    op: &str,
    p: &Principal,
) -> Option<Result<(), AppError>> {
    available(h, "db1");
    let s = &h.services;
    Some(match op {
        "listQueryHistory" => {
            // Another principal's statement, so the per-compute filter runs.
            let mut other = entry("someone_else", Uuid::new_v4(), 1);
            other.workspace_id = p.tenant.workspace_id;
            s.insights
                .record(vec![(p.tenant.account_id, other)])
                .await
                .unwrap();
            s.insights
                .list_query_history(p, HistoryFilter::default(), None)
                .await
                .map(drop)
        }
        "setDatabaseInstanceState" => {
            let req = SetInstanceState {
                state: "running".into(),
                capacity: Some("CU_2".into()),
                ..Default::default()
            };
            s.oltp.set_state(p, "db1", req).await.map(drop)
        }
        "listDatabaseBackups" => s.oltp.list_backups(p, "db1").await.map(drop),
        "createDatabaseBackup" => s.oltp.create_backup(p, "db1").await.map(drop),
        _ => return None,
    })
}

fn available(h: &Harness, name: &str) {
    let mut mem = h.mem.lock().unwrap();
    for i in mem.instances.iter_mut().filter(|i| i.name == name) {
        if i.state == InstanceState::Provisioning {
            i.state = InstanceState::Available;
        }
    }
}

fn state(s: &str) -> SetInstanceState {
    SetInstanceState {
        state: s.into(),
        ..Default::default()
    }
}

async fn finish(h: &Harness, job: Uuid, result: &str) -> crate::application::scheduler::JobSpec {
    let s = &h.services.scheduler;
    let claim = s
        .claim("agent-a", super::managed(), &job.to_string())
        .await
        .unwrap();
    assert!(
        s.complete("agent-a", &job.to_string(), 0, result)
            .await
            .unwrap()
    );
    claim.spec.unwrap()
}

#[tokio::test]
async fn an_instance_stops_and_starts_through_jobs() {
    let h = harness();
    seed(&h).await;
    available(&h, "db1");
    let (admin, s) = (int("admin"), &h.services.oltp);
    let i = s.set_state(&admin, "db1", state("stopped")).await.unwrap();
    assert_eq!(i.state, InstanceState::Stopping);
    let spec = finish(&h, i.last_job_id, "{}").await;
    assert_eq!(spec.wire_kind(), "oltp_state");
    assert!(
        spec.oltp_provision.as_ref().unwrap().drop,
        "a stop refuses connections"
    );
    assert_eq!(
        s.get_instance(&admin, "db1").await.unwrap().state,
        InstanceState::Stopped
    );
    let again = s.set_state(&admin, "db1", state("stopped")).await.unwrap();
    assert_eq!(again.last_job_id, i.last_job_id, "already stopped: no job");
    let r = s.create_backup(&admin, "db1").await;
    assert!(matches!(r, Err(AppError::FailedPrecondition(_))), "{r:?}");
    let mut start = state("running");
    start.capacity = Some("CU_4".into());
    start.backup_retention_days = Some(14);
    let i = s.set_state(&admin, "db1", start).await.unwrap();
    assert_eq!(
        (i.state, i.capacity.as_str(), i.backup_retention_days),
        (InstanceState::Starting, "CU_4", 14)
    );
    let spec = finish(&h, i.last_job_id, "{}").await;
    assert!(!spec.oltp_provision.unwrap().drop);
    assert_eq!(
        s.get_instance(&admin, "db1").await.unwrap().state,
        InstanceState::Available
    );
    let mut bad = state("running");
    bad.capacity = Some("CU_3".into());
    assert!(matches!(
        s.set_state(&admin, "db1", bad).await,
        Err(AppError::InvalidParameter(_))
    ));
    h.authz.denied.lock().unwrap().push("can_manage".into());
    let r = s.set_state(&int("bob"), "db1", state("stopped")).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
}

#[tokio::test]
async fn backups_are_jobs_listed_with_their_state_and_taken_daily() {
    let h = harness();
    seed(&h).await;
    available(&h, "db1");
    let (admin, s) = (int("admin"), &h.services.oltp);
    let b = s.create_backup(&admin, "db1").await.unwrap();
    assert_eq!((b.state(), b.expires_at), ("running", None));
    let spec = finish(&h, b.id, r#"{"size_bytes": 2048}"#).await;
    assert_eq!(spec.wire_kind(), "oltp_backup");
    let listed = s.list_backups(&admin, "db1").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].state(), listed[0].size_bytes),
        ("succeeded", Some(2048))
    );
    assert_eq!(listed[0].job_status, JobStatus::Succeeded);
    assert_eq!(
        s.schedule_backups().await.unwrap(),
        1,
        "db1 is due its daily backup"
    );
    assert_eq!(
        s.schedule_backups().await.unwrap(),
        0,
        "and only once a day"
    );
    let listed = s.list_backups(&admin, "db1").await.unwrap();
    let scheduled = listed.iter().find(|b| b.expires_at.is_some()).unwrap();
    assert_eq!(
        scheduled.expires_at,
        Some(scheduled.created_at + Duration::days(7))
    );
}

fn entry(principal: &str, compute: Uuid, started_at: i64) -> QueryHistoryEntry {
    QueryHistoryEntry {
        statement_id: Uuid::new_v4(),
        workspace_id: Tenant::dev().workspace_id,
        principal: principal.into(),
        compute_id: compute,
        compute_name: "wh".into(),
        source: "sql_editor".into(),
        statement_kind: "SELECT".into(),
        tables: vec!["c.s.t1".into()],
        status: "succeeded".into(),
        error_class: None,
        started_at,
        duration_ms: Some(3),
        rows: Some(1),
        bytes_read: None,
    }
}

// covers("AC-INS-01")
#[tokio::test]
async fn history_shows_own_statements_and_everyone_s_on_monitored_computes() {
    let h = harness();
    seed(&h).await;
    let acc = Tenant::dev().account_id;
    let (wh, other) = (Uuid::new_v4(), Uuid::new_v4());
    let rows = vec![
        (acc, entry("alice", wh, 3)),
        (acc, entry("bob", wh, 2)),
        (acc, entry("bob", other, 1)),
    ];
    let s = &h.services.insights;
    assert_eq!(s.record(rows).await.unwrap(), 3);
    let mut text = entry("bob", wh, 4);
    text.statement_kind = "SELECT * FROM secrets".into();
    assert!(
        s.record(vec![(acc, text)]).await.is_err(),
        "M1 only: no text"
    );
    h.authz.denied.lock().unwrap().push("can_monitor".into());
    let (mine, _) = s
        .list_query_history(&int("alice"), HistoryFilter::default(), None)
        .await
        .unwrap();
    assert_eq!(
        mine.iter()
            .map(|e| e.principal.as_str())
            .collect::<Vec<_>>(),
        vec!["alice"]
    );
    h.authz.denied.lock().unwrap().clear();
    let wh_object = format!("compute:{other}");
    h.authz
        .denied_on
        .lock()
        .unwrap()
        .push(("can_monitor".into(), wh_object));
    let (seen, _) = s
        .list_query_history(&int("alice"), HistoryFilter::default(), None)
        .await
        .unwrap();
    assert_eq!(
        seen.len(),
        2,
        "CAN_MONITOR on wh adds bob's statement there only"
    );
    assert!(seen[0].started_at > seen[1].started_at, "newest first");
    let only_bob = HistoryFilter {
        principal: Some("bob".into()),
        ..Default::default()
    };
    let (bob, _) = s
        .list_query_history(&int("bob"), only_bob, None)
        .await
        .unwrap();
    assert_eq!(bob.len(), 2);
}

#[tokio::test]
async fn a_warehouse_session_starts_a_stopped_warehouse_and_acts_for_the_caller() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let req = CreateCompute {
        name: "wh-1".into(),
        engine: "duckdb".into(),
        kind: "sql_warehouse".into(),
        ..Default::default()
    };
    let wh = h
        .services
        .compute
        .create(&admin, req)
        .await
        .unwrap()
        .compute
        .id;
    for c in h
        .mem
        .lock()
        .unwrap()
        .compute
        .computes
        .iter_mut()
        .filter(|c| c.id == wh)
    {
        c.state = ComputeState::Stopped;
    }
    let caller = TokenCaller {
        tenant: Tenant::dev(),
        principal_id: principal_id("admin"),
        expires_at: chrono::Utc::now().timestamp() + 60,
    };
    let s = &h.services.gateway;
    let r = s.warehouse_session(caller, wh, Uuid::new_v4()).await;
    assert!(
        matches!(r, Err(AppError::Unauthenticated(_))),
        "an unknown principal id"
    );
    h.mem
        .lock()
        .unwrap()
        .principals
        .push((caller.principal_id, "admin".into()));
    let session = s
        .warehouse_session(caller, wh, Uuid::new_v4())
        .await
        .unwrap();
    assert_eq!(
        (session.principal.as_str(), session.warehouse.state),
        ("admin", "starting")
    );
    assert!(session.catalog_token.starts_with("job:"));
    h.authz.denied.lock().unwrap().push("can_use".into());
    let r = s.warehouse_session(caller, wh, Uuid::new_v4()).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
}

#[tokio::test]
async fn expired_backups_are_deleted_by_a_job_then_forgotten() {
    let h = harness();
    seed(&h).await;
    available(&h, "db1");
    let (admin, s) = (int("admin"), &h.services.oltp);
    assert_eq!(s.schedule_backups().await.unwrap(), 1);
    let backup = s.list_backups(&admin, "db1").await.unwrap()[0].clone();
    assert_eq!(s.expire_backups().await.unwrap(), (0, 0), "not expired yet");
    *h.clock.0.lock().unwrap() += Duration::days(8);
    assert_eq!(
        s.expire_backups().await.unwrap(),
        (0, 0),
        "its dump is still being taken"
    );
    let dump = finish(&h, backup.id, r#"{"size_bytes": 1}"#).await;
    assert_eq!(
        dump.oltp_provision.as_ref().unwrap().backup_id,
        Some(backup.id),
        "a backup is written under its own id"
    );
    assert_eq!(s.expire_backups().await.unwrap(), (1, 0));
    assert_eq!(
        s.expire_backups().await.unwrap(),
        (0, 0),
        "one deletion at a time"
    );
    let deletion = h.mem.lock().unwrap().daily.deletions[0].1;
    let spec = finish(&h, deletion, r#"{"deleted": true}"#).await;
    assert_eq!(spec.wire_kind(), "oltp_backup");
    assert!(spec.oltp_provision.as_ref().unwrap().drop);
    assert_eq!(
        spec.oltp_provision.as_ref().unwrap().backup_id,
        Some(backup.id),
        "names the backup"
    );
    assert_eq!(spec.catalog, "", "the catalog is not overloaded");
    assert_eq!(s.expire_backups().await.unwrap(), (0, 1));
    let mem = h.mem.lock().unwrap();
    assert!(mem.daily.backups.iter().all(|(_, b)| b.id != backup.id));
}

#[tokio::test]
async fn the_gateway_records_secret_keys_for_writers_only() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let scope = h
        .services
        .workspace_objects
        .create_scope(&admin, "keys")
        .await
        .unwrap();
    let caller = TokenCaller {
        tenant: Tenant::dev(),
        principal_id: principal_id("admin"),
        expires_at: chrono::Utc::now().timestamp() + 60,
    };
    h.mem
        .lock()
        .unwrap()
        .principals
        .push((caller.principal_id, "admin".into()));
    let g = &h.services.gateway;
    g.record_secret_key(caller, scope.id, "api_key", Some(42))
        .await
        .unwrap();
    let id = scope.id.to_string();
    let w = &h.services.workspace_objects;
    assert_eq!(
        w.list_secrets(&admin, &id).await.unwrap(),
        vec![("api_key".to_string(), 42)]
    );
    g.record_secret_key(caller, scope.id, "api_key", None)
        .await
        .unwrap();
    assert!(w.list_secrets(&admin, &id).await.unwrap().is_empty());
    let r = g.record_secret_key(caller, scope.id, "a/b", Some(1)).await;
    assert!(matches!(r, Err(AppError::InvalidParameter(_))), "{r:?}");
    let r = g
        .record_secret_key(caller, Uuid::new_v4(), "k", Some(1))
        .await;
    assert!(matches!(r, Err(AppError::NotFound(..))), "{r:?}");
    h.authz.denied.lock().unwrap().push("can_write".into());
    let r = g.record_secret_key(caller, scope.id, "k", Some(1)).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
}
