//! Security review 2026-12-11, finding 1, over the fakes: submitJob refuses
//! internal kinds, a claim rebuilds an internal job's spec from its record
//! in the job's own workspace (never from the payload), and a completion
//! changes only a record of the job's workspace.

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::jobs::SubmitJob;
use super::fakes::{Harness, harness};
use super::{int, seed};
use crate::domain::oltp::database_of;
use crate::domain::{InstanceState, Job, JobKind, JobStatus, NewJob};
use lake_kernel::application::AppError;
use lake_kernel::domain::Tenant;

/// A job written straight into the store, as if its row had been tampered with.
fn plant(h: &Harness, kind: JobKind, payload: Value) -> String {
    let new = NewJob {
        id: Uuid::new_v4(),
        workspace_id: Tenant::dev().workspace_id,
        kind,
        owner: "mallory".into(),
        payload,
        max_attempts: 1,
    };
    let job = Job::submit(new, Utc::now()).unwrap();
    let id = job.id.to_string();
    h.mem.lock().unwrap().jobs.push(job);
    id
}

fn job(h: &Harness, id: &str) -> Job {
    let mem = h.mem.lock().unwrap();
    mem.jobs
        .iter()
        .find(|j| j.id.to_string() == id)
        .unwrap()
        .clone()
}

#[tokio::test]
async fn submit_job_refuses_every_internal_kind() {
    let h = harness();
    seed(&h).await;
    for kind in ["serve_copy", "sync_table", "change_feed", "oltp_provision"] {
        let req = SubmitJob {
            kind: kind.into(),
            max_attempts: None,
            payload: json!({ "instance_id": Uuid::nil().to_string(), "database": "db_x", "drop": true }),
        };
        let r = h.services.jobs.submit(&int("mallory"), req).await;
        assert!(
            matches!(r, Err(AppError::InvalidParameter(_))),
            "{kind}: {r:?}"
        );
    }
    let sql = SubmitJob {
        kind: "sql".into(),
        max_attempts: None,
        payload: json!({ "catalog": "c", "sql": "SELECT 1" }),
    };
    assert!(h.services.jobs.submit(&int("mallory"), sql).await.is_ok());
}

#[tokio::test]
async fn a_planted_provision_job_gets_its_instances_own_database_and_never_drops() {
    let h = harness();
    seed(&h).await;
    let db1 = h
        .services
        .oltp
        .get_instance(&int("admin"), "db1")
        .await
        .unwrap();
    let db2 = h
        .services
        .oltp
        .get_instance(&int("admin"), "db2")
        .await
        .unwrap();
    let payload =
        json!({ "instance_id": db1.id.to_string(), "database": db2.database(), "drop": true });
    let id = plant(&h, JobKind::OltpProvision, payload);
    let claim = h
        .services
        .scheduler
        .claim("agent-a", super::managed(), &id)
        .await
        .unwrap();
    let spec = claim.spec.unwrap().oltp_provision.unwrap();
    assert_eq!(
        (spec.database.as_str(), spec.drop),
        (db1.database().as_str(), false)
    );
}

#[tokio::test]
async fn a_planted_sync_job_copies_only_what_its_synced_table_names() {
    let h = harness();
    let ids = seed(&h).await;
    let synced = h
        .services
        .oltp
        .get_synced(&int("admin"), &ids.oltp.synced)
        .await
        .unwrap();
    let db1 = h
        .services
        .oltp
        .get_instance(&int("admin"), "db1")
        .await
        .unwrap();
    let payload = json!({
        "synced_table_id": ids.oltp.synced, "source_table_id": Uuid::nil().to_string(),
        "catalog": "other", "source_table": "c.s.t", "snapshot_id": 42,
        "database": "db_victim", "target_table": "public.victim", "drop": true,
    });
    let id = plant(&h, JobKind::SyncTable, payload);
    let claim = h
        .services
        .scheduler
        .claim("agent-a", super::managed(), &id)
        .await
        .unwrap();
    let spec = claim.spec.unwrap();
    assert_eq!(spec.catalog, "c");
    let sync = spec.sync_table.unwrap();
    assert!(!sync.drop, "a drop comes only from a cleanup record");
    assert_eq!(sync.database, db1.database());
    assert_eq!(sync.target_table, synced.target_table);
    assert_eq!(sync.source_table, synced.source_table);
}

#[tokio::test]
async fn a_job_naming_another_workspaces_record_is_refused() {
    let h = harness();
    seed(&h).await;
    let db1 = h
        .services
        .oltp
        .get_instance(&int("admin"), "db1")
        .await
        .unwrap();
    // The instance lives in another workspace; the planted job in the dev one.
    let elsewhere = Uuid::new_v4();
    for i in &mut h.mem.lock().unwrap().instances {
        if i.id == db1.id {
            i.workspace_id = elsewhere;
        }
    }
    let payload =
        json!({ "instance_id": db1.id.to_string(), "database": db1.database(), "drop": true });
    let id = plant(&h, JobKind::OltpProvision, payload);
    let claim = h
        .services
        .scheduler
        .claim("agent-a", super::managed(), &id)
        .await
        .unwrap();
    assert!(!claim.granted);
    let failed = job(&h, &id);
    assert_eq!(failed.status, JobStatus::Failed);
    assert!(failed.error.unwrap().contains("deleted"));
}

#[tokio::test]
async fn a_cleanup_drops_what_its_record_names_whatever_the_payload_says() {
    let h = harness();
    let ids = seed(&h).await;
    let admin = int("admin");
    let synced = h
        .services
        .oltp
        .get_synced(&admin, &ids.oltp.spare_synced)
        .await
        .unwrap();
    let cleanup = h
        .services
        .oltp
        .delete_synced(&admin, &ids.oltp.spare_synced)
        .await
        .unwrap();
    for j in &mut h.mem.lock().unwrap().jobs {
        if j.id == cleanup {
            j.payload["database"] = json!("db_victim");
            j.payload["target_table"] = json!("public.victim");
        }
    }
    let claim = h
        .services
        .scheduler
        .claim("agent-a", super::managed(), &cleanup.to_string())
        .await
        .unwrap();
    let spec = claim.spec.unwrap().sync_table.unwrap();
    assert!(spec.drop);
    assert_eq!(spec.database, database_of(synced.instance_id));
    assert_eq!(spec.target_table, synced.target_table);
}

#[tokio::test]
async fn a_completion_never_changes_a_record_of_another_workspace() {
    let h = harness();
    seed(&h).await;
    let db1 = h
        .services
        .oltp
        .get_instance(&int("admin"), "db1")
        .await
        .unwrap();
    let id = db1.last_job_id.to_string();
    let s = &h.services.scheduler;
    assert!(
        s.claim("agent-a", super::managed(), &id)
            .await
            .unwrap()
            .granted
    );
    // Move the instance away while its job runs.
    for i in &mut h.mem.lock().unwrap().instances {
        if i.id == db1.id {
            i.workspace_id = Uuid::new_v4();
        }
    }
    assert!(s.complete("agent-a", &id, 0, "{}").await.unwrap());
    let mem = h.mem.lock().unwrap();
    let i = mem.instances.iter().find(|i| i.id == db1.id).unwrap();
    assert_eq!(i.state, InstanceState::Provisioning);
}
