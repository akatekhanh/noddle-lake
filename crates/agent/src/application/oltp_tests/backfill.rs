//! Backfill (AC-OLTP-04) and cleanup jobs over the fakes of `super`.

use super::*;

async fn run_job(world: &Shared, job: &ClaimedJob) -> serde_json::Value {
    let out = executor(world).execute(job, no_cancel(), &NoProgress).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    summary
}

fn backfill_job() -> ClaimedJob {
    let mut j = job(JobKind::ChangeFeed);
    if let Some(f) = j.spec.change_feed.as_mut() {
        f.backfill = true;
    }
    j
}

// covers("AC-OLTP-04")
#[tokio::test]
async fn a_backfill_copies_a_snapshot_taken_after_the_slot_then_applies_the_whole_slot() {
    let world: Shared = Arc::default();
    {
        let mut w = world.lock().unwrap();
        w.wal = wal();
        // 4001 rows: two full batches and a last one of 1 row.
        w.source = (0..4001)
            .map(|i| vec![Some(i.to_string()), Some(format!("r{i}"))])
            .collect();
        // A table some earlier feed filled: copied again from scratch.
        w.lake_lsn = Some("0/900".into());
        w.lake_slot = Some("noddle_feed_0".into());
    }
    let summary = run_job(&world, &backfill_job()).await;
    assert_eq!(summary["backfilled_rows"], 4001);
    assert_eq!(
        summary["applied_transactions"], 2,
        "the lsn restarts at 0/0"
    );
    {
        let w = world.lock().unwrap();
        assert_eq!(
            w.events,
            vec![
                "lock",
                "ensure",
                "describe",
                "snapshot",
                "lake delete+insert 2000",
                "lake insert 2000",
                "lake insert 1+mark",
                "close",
                "peek",
                "lake commit 0/200",
                "advance 0/200"
            ]
        );
        assert_eq!(w.lake_slot.as_deref(), Some("noddle_feed_1"));
    }
    // A retried first run finds this slot's marker and copies nothing again.
    world.lock().unwrap().events.clear();
    let summary = run_job(&world, &backfill_job()).await;
    assert_eq!(summary["backfilled_rows"], serde_json::Value::Null);
    let w = world.lock().unwrap();
    // The slot already advanced past everything: nothing to peek or apply.
    assert_eq!(w.events, vec!["lock", "ensure", "describe", "peek"]);
}

// covers("AC-OLTP-04")
#[tokio::test]
async fn an_empty_source_still_clears_and_marks_the_table() {
    let world: Shared = Arc::default();
    let summary = run_job(&world, &backfill_job()).await;
    assert_eq!(summary["backfilled_rows"], 0);
    let w = world.lock().unwrap();
    assert!(
        w.events.contains(&"lake delete+mark".to_string()),
        "{:?}",
        w.events
    );
}

#[tokio::test]
async fn cleanup_jobs_drop_the_table_or_the_slot_and_tolerate_a_dropped_database() {
    let world: Shared = Arc::default();
    world.lock().unwrap().database_exists = true;
    let mut synced = job(JobKind::SyncTable);
    if let Some(t) = synced.spec.sync_table.as_mut() {
        t.drop = true;
    }
    let mut feed = job(JobKind::ChangeFeed);
    if let Some(f) = feed.spec.change_feed.as_mut() {
        f.drop = true;
    }
    assert_eq!(run_job(&world, &synced).await["dropped"], true);
    assert_eq!(run_job(&world, &feed).await["dropped"], true);
    assert_eq!(
        world.lock().unwrap().events,
        vec!["drop table app.orders", "drop slot noddle_feed_1"]
    );
    // The instance was dropped first: nothing is left, and that is success.
    world.lock().unwrap().database_exists = false;
    assert_eq!(run_job(&world, &feed).await["dropped"], false);
    assert_eq!(run_job(&world, &synced).await["dropped"], false);
    assert_eq!(world.lock().unwrap().events.len(), 2);
}
