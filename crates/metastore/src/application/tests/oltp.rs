//! Operational Postgres over the fakes: who may sync what, the policy
//! refusal, run-as of refreshes, and what completed jobs record.

use super::super::oltp::{CreateChangeFeed, CreateSyncedTable};
use super::fakes::{Harness, harness};
use super::{int, seed};
use crate::domain::{InstanceState, JobKind, JobStatus};
use lake_kernel::application::AppError;

fn sync_req(source: &str, target: &str, mode: &str) -> CreateSyncedTable {
    CreateSyncedTable {
        instance: "db1".into(),
        source_table: source.into(),
        target_table: target.into(),
        mode: Some(mode.into()),
    }
}

fn job_of(h: &Harness, id: uuid::Uuid) -> crate::domain::Job {
    let mem = h.mem.lock().unwrap();
    mem.jobs.iter().find(|j| j.id == id).unwrap().clone()
}

// covers("AC-OLTP-03")
#[tokio::test]
async fn a_source_with_a_policy_is_refused_and_a_denied_manage_stops_the_sync() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    s.policies
        .set_column_mask(&admin, "c.s.t3", ("id", "id * 0"))
        .await
        .unwrap();
    let r = s
        .oltp
        .create_synced(&admin, sync_req("c.s.t3", "p1", "SNAPSHOT"))
        .await;
    assert!(
        matches!(&r, Err(AppError::PermissionDenied(m)) if m.contains("column mask")),
        "{r:?}"
    );
    s.policies
        .remove_column_mask(&admin, "c.s.t3", "id")
        .await
        .unwrap();
    assert!(
        s.oltp
            .create_synced(&admin, sync_req("c.s.t3", "p1", "SNAPSHOT"))
            .await
            .is_ok()
    );
    h.authz.denied.lock().unwrap().push("can_manage".into());
    let r = s
        .oltp
        .create_synced(&int("bob"), sync_req("c.s.t3", "p2", "SNAPSHOT"))
        .await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
}

#[tokio::test]
async fn instances_get_a_database_per_id_and_become_available_when_provisioned() {
    let h = harness();
    seed(&h).await;
    let s = &h.services;
    let db1 = s.oltp.get_instance(&int("admin"), "db1").await.unwrap();
    assert_eq!(db1.state, InstanceState::Provisioning);
    assert_eq!(db1.database(), format!("db_{}", db1.id.simple()));
    let r = s.oltp.delete_instance(&int("admin"), "db1").await;
    assert!(
        matches!(r, Err(AppError::InvalidParameter(_))),
        "has dependents"
    );
    let job = db1.last_job_id.to_string();
    let claim = s
        .scheduler
        .claim("agent-a", super::managed(), &job)
        .await
        .unwrap();
    let spec = claim.spec.unwrap().oltp_provision.unwrap();
    assert_eq!(
        (spec.database.as_str(), spec.drop),
        (db1.database().as_str(), false)
    );
    assert!(
        s.scheduler
            .complete("agent-a", &job, 0, "{}")
            .await
            .unwrap()
    );
    let db1 = s.oltp.get_instance(&int("admin"), "db1").await.unwrap();
    assert_eq!(db1.state, InstanceState::Available);
}

#[tokio::test]
async fn refreshes_run_as_the_creator_and_snapshot_mode_cannot_refresh() {
    let h = harness();
    seed(&h).await;
    let (admin, bob, s) = (int("admin"), int("bob"), &h.services);
    let pinned = s
        .oltp
        .create_synced(&admin, sync_req("c.s.t3", "p1", "SNAPSHOT"))
        .await
        .unwrap();
    let r = s.oltp.refresh_synced(&admin, &pinned.id.to_string()).await;
    assert!(matches!(r, Err(AppError::InvalidParameter(_))), "{r:?}");
    let synced = s
        .oltp
        .create_synced(&admin, sync_req("c.s.t3", "p2", "TRIGGERED"))
        .await
        .unwrap();
    let again = s
        .oltp
        .refresh_synced(&bob, &synced.id.to_string())
        .await
        .unwrap();
    let job = job_of(&h, again.last_job_id);
    assert_eq!(
        (job.kind, job.owner.as_str(), job.run_as.as_str()),
        (JobKind::SyncTable, "bob", "admin")
    );
    let feed = CreateChangeFeed {
        instance: "db1".into(),
        source_table: "orders".into(),
        target_table: "c.s.t3".into(),
    };
    let feed = s.oltp.create_feed(&admin, feed).await.unwrap();
    assert_eq!(feed.source_table, "public.orders");
    let refreshed = s
        .oltp
        .refresh_feed(&bob, &feed.id.to_string())
        .await
        .unwrap();
    assert_eq!(job_of(&h, refreshed.last_job_id).run_as, "admin");
}

// covers("AC-OLTP-03")
#[tokio::test]
async fn a_claim_refuses_a_sync_whose_source_gained_a_policy() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let synced = s
        .oltp
        .create_synced(&admin, sync_req("c.s.t3", "p1", "TRIGGERED"))
        .await
        .unwrap();
    s.policies
        .set_row_filter(&admin, "c.s.t3", "id > 1")
        .await
        .unwrap();
    let job = synced.last_job_id;
    let claim = s
        .scheduler
        .claim("agent-a", super::managed(), &job.to_string())
        .await
        .unwrap();
    assert!(!claim.granted);
    let failed = job_of(&h, job);
    assert_eq!(failed.status, JobStatus::Failed);
    assert!(failed.error.unwrap().contains("row filter"));
}

#[tokio::test]
async fn completed_jobs_record_the_snapshot_and_the_lsn() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let synced = s
        .oltp
        .create_synced(&admin, sync_req("c.s.t3", "p1", "TRIGGERED"))
        .await
        .unwrap();
    let job = synced.last_job_id.to_string();
    let spec = s
        .scheduler
        .claim("a", super::managed(), &job)
        .await
        .unwrap()
        .spec
        .unwrap();
    assert_eq!(spec.sync_table.unwrap().snapshot_id, 42);
    assert!(s.scheduler.complete("a", &job, 0, "{}").await.unwrap());
    let got = s
        .oltp
        .get_synced(&admin, &synced.id.to_string())
        .await
        .unwrap();
    assert_eq!(got.synced_snapshot_id, Some(42));
    let feed = CreateChangeFeed {
        instance: "db1".into(),
        source_table: "orders".into(),
        target_table: "c.s.t3".into(),
    };
    let feed = s.oltp.create_feed(&admin, feed).await.unwrap();
    let job = feed.last_job_id.to_string();
    let spec = s
        .scheduler
        .claim("a", super::managed(), &job)
        .await
        .unwrap()
        .spec
        .unwrap();
    assert_eq!(spec.change_feed.unwrap().slot_name, feed.slot_name());
    let result = r#"{"lsn":"0/16B3748"}"#;
    assert!(s.scheduler.complete("a", &job, 0, result).await.unwrap());
    let got = s.oltp.get_feed(&admin, &feed.id.to_string()).await.unwrap();
    assert_eq!(got.applied_lsn.as_deref(), Some("0/16B3748"));
}
