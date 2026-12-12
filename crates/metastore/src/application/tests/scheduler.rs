//! The scheduler over the fake queue: claims, leases, the sweeper, results.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Duration;
use serde_json::json;
use uuid::Uuid;

use super::super::jobs::SubmitJob;
use super::fakes::{Harness, harness};
use super::{int, seed};
use crate::domain::{JobKind, JobStatus};

async fn sql_job(h: &Harness) -> String {
    let req = SubmitJob {
        kind: "sql".into(),
        max_attempts: Some(2),
        payload: json!({ "catalog": "c", "sql": "SELECT 1" }),
    };
    h.services
        .jobs
        .submit(&int("alice"), req)
        .await
        .unwrap()
        .job
        .id
        .to_string()
}

fn status(h: &Harness, id: &str) -> (JobStatus, i32) {
    let mem = h.mem.lock().unwrap();
    let j = mem.jobs.iter().find(|j| j.id.to_string() == id).unwrap();
    (j.status, j.attempt)
}

#[tokio::test]
async fn one_claim_wins_and_carries_a_job_token() {
    let h = harness();
    seed(&h).await;
    let id = sql_job(&h).await;
    let s = &h.services.scheduler;
    let offers = s
        .offers(super::managed(), &[JobKind::Sql], 10)
        .await
        .unwrap();
    assert!(offers.iter().any(|(o, _)| o.to_string() == id));
    let a = s.claim("agent-a", super::managed(), &id).await.unwrap();
    let b = s.claim("agent-b", super::managed(), &id).await.unwrap();
    assert!(a.granted && !b.granted);
    let spec = a.spec.unwrap();
    assert_eq!(spec.run_as, "alice");
    assert_eq!(spec.sql, "SELECT 1");
    let token = spec.catalog_token.strip_prefix("job:").unwrap();
    let body = token.strip_suffix(".fake").unwrap();
    let claims: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
    assert_eq!(claims["sub"], "alice");
    assert_eq!(claims["job"], id);
    assert!(
        !s.claim("agent-a", super::managed(), &Uuid::nil().to_string())
            .await
            .unwrap()
            .granted
    );
}

#[tokio::test]
async fn an_expired_lease_returns_the_job_with_its_attempt_count() {
    let h = harness();
    seed(&h).await;
    let id = sql_job(&h).await;
    let s = &h.services.scheduler;
    assert!(
        s.claim("agent-a", super::managed(), &id)
            .await
            .unwrap()
            .granted
    );
    *h.clock.0.lock().unwrap() += Duration::seconds(20);
    let uuid = Uuid::parse_str(&id).unwrap();
    assert_eq!(s.heartbeat("agent-a", &[uuid]).await.unwrap().0, vec![uuid]);
    assert!(
        s.heartbeat("agent-b", &[uuid]).await.unwrap().0.is_empty(),
        "not its lease"
    );
    assert_eq!(s.sweep().await.unwrap(), 0, "renewed lease");
    *h.clock.0.lock().unwrap() += Duration::seconds(31);
    assert_eq!(s.sweep().await.unwrap(), 1);
    assert_eq!(status(&h, &id), (JobStatus::Pending, 1));
    assert!(
        !s.complete("agent-a", &id, 0, "{}").await.unwrap(),
        "stale result"
    );
    let again = s.claim("agent-b", super::managed(), &id).await.unwrap();
    assert!(again.granted);
    assert_eq!(again.attempt, 2);
    *h.clock.0.lock().unwrap() += Duration::seconds(31);
    s.sweep().await.unwrap();
    assert_eq!(status(&h, &id).0, JobStatus::Failed, "no attempts left");
}

#[tokio::test]
async fn results_finish_jobs_and_mark_marts_served() {
    let h = harness();
    let ids = seed(&h).await;
    let s = &h.services.scheduler;
    let copy = {
        let mem = h.mem.lock().unwrap();
        mem.marts
            .iter()
            .find(|m| m.id.to_string() == ids.mart)
            .unwrap()
            .last_job_id
            .to_string()
    };
    let claim = s.claim("agent-a", super::managed(), &copy).await.unwrap();
    let spec = claim.spec.unwrap().serve_copy.unwrap();
    assert_eq!((spec.snapshot_id, spec.target_table.as_str()), (42, "m1"));
    assert!(
        s.complete("agent-a", &copy, 0, r#"{"rows": 3}"#)
            .await
            .unwrap()
    );
    assert_eq!(status(&h, &copy).0, JobStatus::Succeeded);
    let mart = h.mem.lock().unwrap().marts[0].clone();
    assert_eq!(mart.served_snapshot_id, Some(42));
    let sql = sql_job(&h).await;
    s.claim("agent-a", super::managed(), &sql).await.unwrap();
    assert!(s.fail("agent-a", &sql, 0, ("boom", true)).await.unwrap());
    assert_eq!(status(&h, &sql), (JobStatus::Pending, 1));
    s.claim("agent-a", super::managed(), &sql).await.unwrap();
    assert!(s.fail("agent-a", &sql, 0, ("boom", true)).await.unwrap());
    assert_eq!(status(&h, &sql).0, JobStatus::Failed);
}

#[tokio::test]
async fn cancelled_jobs_are_reported_to_their_agent() {
    let h = harness();
    seed(&h).await;
    let id = sql_job(&h).await;
    let s = &h.services.scheduler;
    s.claim("agent-a", super::managed(), &id).await.unwrap();
    h.services.jobs.cancel(&int("alice"), &id).await.unwrap();
    let uuid = Uuid::parse_str(&id).unwrap();
    assert_eq!(s.cancelled(&[uuid]).await.unwrap(), vec![uuid]);
}
