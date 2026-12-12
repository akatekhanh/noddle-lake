//! Phase-3 follow-ups over the fakes: database instance ACLs (AC-OLTP-05),
//! the cleanup jobs of deleted synced tables and feeds, and when a feed run
//! backfills (AC-OLTP-04).

use super::super::oltp::CreateChangeFeed;
use super::fakes::{Harness, harness};
use super::{int, seed};
use crate::domain::{JobKind, JobStatus};
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::AppError;
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, RelationTuple, TupleOp};

fn change(principal: &str, add: &[&str], remove: &[&str]) -> Vec<RawChange> {
    let owned = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    vec![RawChange {
        principal: principal.into(),
        add: owned(add),
        remove: owned(remove),
    }]
}

fn outbox(h: &Harness) -> Vec<TupleOp> {
    h.mem.lock().unwrap().outbox.clone()
}

fn job_of(h: &Harness, id: uuid::Uuid) -> crate::domain::Job {
    let mem = h.mem.lock().unwrap();
    mem.jobs.iter().find(|j| j.id == id).unwrap().clone()
}

// covers("AC-OLTP-05")
#[tokio::test]
async fn instance_grants_are_tuples_through_the_outbox_and_is_owner_is_refused() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services.oltp);
    let db2 = s.get_instance(&admin, "db2").await.unwrap();
    let granted = RelationTuple::new(
        user("bob"),
        "g_can_use",
        object(AuthzKind::DatabaseInstance, db2.id),
    );
    let acl = s
        .update_permissions(&admin, "db2", change("bob", &["CAN_USE"], &[]))
        .await
        .unwrap();
    let levels: Vec<_> = acl
        .iter()
        .map(|a| (a.principal.as_str(), a.privileges.clone()))
        .collect();
    assert!(
        levels.contains(&("bob", vec!["CAN_USE".to_string()])),
        "{levels:?}"
    );
    assert!(
        levels.contains(&("admin", vec!["IS_OWNER".to_string()])),
        "{levels:?}"
    );
    assert!(outbox(&h).contains(&TupleOp::Write(granted.clone())));

    let r = s
        .update_permissions(&admin, "db2", change("bob", &["IS_OWNER"], &[]))
        .await;
    assert!(matches!(r, Err(AppError::InvalidParameter(_))), "{r:?}");

    s.update_permissions(&admin, "db2", change("bob", &[], &["CAN_USE"]))
        .await
        .unwrap();
    assert!(outbox(&h).contains(&TupleOp::Delete(granted.clone())));

    // A grant still standing when the instance goes is deleted with it.
    s.update_permissions(&admin, "db2", change("carol", &["CAN_MANAGE"], &[]))
        .await
        .unwrap();
    s.delete_instance(&admin, "db2").await.unwrap();
    let gone = RelationTuple::new(
        user("carol"),
        "g_can_manage",
        object(AuthzKind::DatabaseInstance, db2.id),
    );
    assert!(outbox(&h).contains(&TupleOp::Delete(gone)));
    assert!(h.mem.lock().unwrap().instance_acl.is_empty());
}

#[tokio::test]
async fn deleting_a_synced_table_queues_its_drop_and_strands_its_pending_copy() {
    let h = harness();
    let ids = seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let synced = s.oltp.get_synced(&admin, &ids.oltp.synced).await.unwrap();
    let cleanup = s
        .oltp
        .delete_synced(&admin, &ids.oltp.synced)
        .await
        .unwrap();
    assert_eq!(job_of(&h, cleanup).kind, JobKind::SyncTable);

    // The copy queued before the delete cannot recreate the table.
    let copy = synced.last_job_id.to_string();
    assert!(
        !s.scheduler
            .claim("a", super::managed(), &copy)
            .await
            .unwrap()
            .granted
    );
    let failed = job_of(&h, synced.last_job_id);
    assert_eq!(failed.status, JobStatus::Failed);
    assert!(failed.error.unwrap().contains("deleted"));

    let claim = s
        .scheduler
        .claim("a", super::managed(), &cleanup.to_string())
        .await
        .unwrap();
    let spec = claim.spec.unwrap().sync_table.unwrap();
    assert!(spec.drop);
    assert_eq!(spec.target_table, synced.target_table);
    assert!(
        s.scheduler
            .complete("a", &cleanup.to_string(), 0, "{}")
            .await
            .unwrap()
    );
    // With its last dependent of each kind gone, nothing blocks the instance.
    s.oltp
        .delete_synced(&admin, &ids.oltp.spare_synced)
        .await
        .unwrap();
    s.oltp.delete_feed(&admin, &ids.oltp.feed).await.unwrap();
    s.oltp
        .delete_feed(&admin, &ids.oltp.spare_feed)
        .await
        .unwrap();
    s.oltp.delete_instance(&admin, "db1").await.unwrap();
}

// covers("AC-OLTP-04")
#[tokio::test]
async fn a_new_feed_backfills_until_a_run_succeeds_and_a_deleted_feed_drops_its_slot() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let req = CreateChangeFeed {
        instance: "db1".into(),
        source_table: "orders".into(),
        target_table: "c.s.t3".into(),
    };
    let feed = s.oltp.create_feed(&admin, req).await.unwrap();
    let id = feed.id.to_string();
    // A refresh queued before the first run succeeds backfills too.
    let early = s.oltp.refresh_feed(&admin, &id).await.unwrap();
    for job in [feed.last_job_id, early.last_job_id] {
        let claim = s
            .scheduler
            .claim("a", super::managed(), &job.to_string())
            .await
            .unwrap();
        let spec = claim.spec.unwrap().change_feed.unwrap();
        assert!(spec.backfill && !spec.drop, "{spec:?}");
        let done = r#"{"lsn":"0/0"}"#;
        assert!(
            s.scheduler
                .complete("a", &job.to_string(), 0, done)
                .await
                .unwrap()
        );
    }
    let later = s.oltp.refresh_feed(&admin, &id).await.unwrap();
    let claim = s
        .scheduler
        .claim("a", super::managed(), &later.last_job_id.to_string())
        .await;
    let spec = claim.unwrap().spec.unwrap().change_feed.unwrap();
    assert!(!spec.backfill, "applied once: no more backfill");

    let cleanup = s.oltp.delete_feed(&admin, &id).await.unwrap();
    let claim = s
        .scheduler
        .claim("a", super::managed(), &cleanup.to_string())
        .await
        .unwrap();
    let spec = claim.spec.unwrap().change_feed.unwrap();
    assert!(spec.drop && !spec.backfill);
    assert_eq!(spec.slot_name, feed.slot_name());
    let result = r#"{"lsn":"0/99"}"#;
    assert!(
        s.scheduler
            .complete("a", &cleanup.to_string(), 0, result)
            .await
            .unwrap()
    );
}
