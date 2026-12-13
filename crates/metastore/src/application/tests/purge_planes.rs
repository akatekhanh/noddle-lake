//! The account purge's workspace_purge jobs (ADR-039): queued once per
//! workspace on its data plane, Pending until the job succeeds and Done
//! after, Unavailable when no agent of the plane can run it or the job
//! failed for good; claimed with a spec rebuilt from the job, even while
//! the account is closing; and the purge waiting on them across passes.

use chrono::Duration;
use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::purge::{due_closure, setup};
use super::{int, managed};
use crate::application::jobs::SubmitJob;
use crate::application::platform::purge_planes::{PlaneJobLink, job_id};
use crate::domain::platform_ops::purge::PurgeStep;
use crate::domain::{ConnectedAgent, JobKind, JobStatus};
use crate::ports::purge::{DataPlanePurge, PlaneReach, WorkspacePurge};
use lake_kernel::domain::Tenant;

fn request(prefixes: &[&str]) -> WorkspacePurge {
    let dev = Tenant::dev();
    WorkspacePurge {
        account_id: dev.account_id,
        workspace_id: dev.workspace_id,
        storage_prefixes: prefixes.iter().map(|p| p.to_string()).collect(),
        serving: true,
    }
}

fn connect(h: &Harness, agent: &str, capabilities: &[&str]) {
    h.agents.0.lock().unwrap().push(ConnectedAgent {
        agent_id: agent.into(),
        version: "test".into(),
        capabilities: capabilities.iter().map(|c| c.to_string()).collect(),
        connected_at: chrono::Utc::now(),
        last_heartbeat_at: None,
        free_slots: 1,
        running_jobs: 0,
    });
}

fn link(h: &Harness) -> PlaneJobLink {
    PlaneJobLink::new(h.services.scheduler.core(), Duration::days(7))
}

fn purge_jobs(h: &Harness) -> Vec<crate::domain::Job> {
    let mem = h.mem.lock().unwrap();
    mem.jobs
        .iter()
        .filter(|j| j.kind == JobKind::WorkspacePurge)
        .cloned()
        .collect()
}

fn set_status(h: &Harness, status: JobStatus, error: Option<&str>) {
    let mut mem = h.mem.lock().unwrap();
    for j in mem.jobs.iter_mut() {
        j.status = status;
        j.error = error.map(str::to_string);
    }
}

#[tokio::test]
async fn one_job_per_workspace_from_pending_to_done_across_resumes() {
    let h = harness();
    connect(&h, "agent-a", &["duckdb", "workspace_purge"]);
    let r = request(&[]);
    assert_eq!(
        link(&h).purge_workspace(&r).await.unwrap(),
        PlaneReach::Pending
    );
    let jobs = purge_jobs(&h);
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    assert_eq!(job.id, job_id(r.account_id, r.workspace_id));
    assert_eq!(
        (job.run_as.as_str(), job.owner.as_str()),
        ("system", "system")
    );
    assert_eq!(job.workspace_id, r.workspace_id);
    assert_eq!(job.status, JobStatus::Pending);
    // A resumed purge (a new process, the same link) finds the job.
    assert_eq!(
        link(&h).purge_workspace(&r).await.unwrap(),
        PlaneReach::Pending
    );
    set_status(&h, JobStatus::Running, None);
    assert_eq!(
        link(&h).purge_workspace(&r).await.unwrap(),
        PlaneReach::Pending
    );
    set_status(&h, JobStatus::Succeeded, None);
    assert_eq!(
        link(&h).purge_workspace(&r).await.unwrap(),
        PlaneReach::Done
    );
    assert_eq!(purge_jobs(&h).len(), 1, "queued once");
    // Another workspace of the account gets its own job.
    let mut other = request(&[]);
    other.workspace_id = Uuid::from_u128(77);
    assert_ne!(job_id(other.account_id, other.workspace_id), job.id);
    link(&h).purge_workspace(&other).await.unwrap();
    assert_eq!(purge_jobs(&h).len(), 2);
}

#[tokio::test]
async fn no_capable_agent_of_the_plane_is_unavailable_and_queues_nothing() {
    let h = harness();
    let r = request(&[]);
    let PlaneReach::Unavailable(why) = link(&h).purge_workspace(&r).await.unwrap() else {
        panic!("no agent is connected")
    };
    assert!(why.contains("no agent"), "{why}");
    connect(&h, "agent-a", &["duckdb", "vector_sync"]);
    connect(&h, "elsewhere", &["workspace_purge"]);
    let PlaneReach::Unavailable(why) = link(&h).purge_workspace(&r).await.unwrap() else {
        panic!("the plane's agent is too old and the other is not on the plane")
    };
    assert!(why.contains("none of the 1 connected agent"), "{why}");
    assert!(purge_jobs(&h).is_empty());
    connect(&h, "agent-b", &["workspace_purge"]);
    assert_eq!(
        link(&h).purge_workspace(&r).await.unwrap(),
        PlaneReach::Pending
    );
}

#[tokio::test]
async fn a_failed_or_stuck_job_is_unavailable_with_its_error() {
    let h = harness();
    connect(&h, "a", &["workspace_purge"]);
    let r = request(&[]);
    link(&h).purge_workspace(&r).await.unwrap();
    set_status(
        &h,
        JobStatus::Failed,
        Some("INVALID_PARAMETER_VALUE: purge prefix"),
    );
    let PlaneReach::Unavailable(why) = link(&h).purge_workspace(&r).await.unwrap() else {
        panic!("failed for good")
    };
    assert!(
        why.contains("failed") && why.contains("INVALID_PARAMETER_VALUE"),
        "{why}"
    );
    set_status(&h, JobStatus::Pending, None);
    *h.clock.0.lock().unwrap() += Duration::days(8);
    let PlaneReach::Unavailable(why) = link(&h).purge_workspace(&r).await.unwrap() else {
        panic!("never run within the wait")
    };
    assert!(why.contains("still pending after 7 day"), "{why}");
    assert_eq!(purge_jobs(&h).len(), 1, "nothing queued again");
}

#[tokio::test]
async fn the_claim_hands_the_agent_the_purge_and_submit_job_refuses_the_kind() {
    let h = harness();
    connect(&h, "agent-a", &["workspace_purge"]);
    let prefix = format!("s3://plane/accounts/{}/", Tenant::dev().account_id);
    let r = request(&[prefix.as_str()]);
    link(&h).purge_workspace(&r).await.unwrap();
    let id = job_id(r.account_id, r.workspace_id);
    let offers = h
        .services
        .scheduler
        .offers(managed(), &[JobKind::WorkspacePurge], 5)
        .await
        .unwrap();
    assert_eq!(offers, vec![(id, JobKind::WorkspacePurge)]);
    let claim = h
        .services
        .scheduler
        .claim("agent-a", managed(), &id.to_string())
        .await
        .unwrap();
    assert!(claim.granted);
    let spec = claim.spec.unwrap();
    assert_eq!(spec.run_as, "system");
    assert_eq!(spec.workspace_purge, Some(r));
    let submit = SubmitJob {
        kind: "workspace_purge".into(),
        max_attempts: None,
        payload: serde_json::json!({}),
    };
    let err = h.services.jobs.submit(&int("alice"), submit).await;
    assert!(
        err.unwrap_err()
            .to_string()
            .contains("INVALID_PARAMETER_VALUE")
    );
}

#[tokio::test]
async fn a_tampered_payload_fails_the_job_at_claim() {
    let h = harness();
    connect(&h, "agent-a", &["workspace_purge"]);
    let r = request(&[]);
    link(&h).purge_workspace(&r).await.unwrap();
    {
        let mut mem = h.mem.lock().unwrap();
        mem.jobs[0].payload["account_id"] = serde_json::json!(Uuid::from_u128(9).to_string());
    }
    let id = job_id(r.account_id, r.workspace_id).to_string();
    let claim = h.services.scheduler.claim("agent-a", managed(), &id).await;
    assert!(!claim.unwrap().granted);
    let jobs = purge_jobs(&h);
    assert_eq!(jobs[0].status, JobStatus::Failed);
    assert!(
        jobs[0]
            .error
            .as_deref()
            .unwrap()
            .contains("another account")
    );
}

#[tokio::test]
async fn the_purge_waits_on_pending_workspaces_and_finishes_once_they_are_done() {
    let s = setup(false);
    s.fake.w().reaches = vec![PlaneReach::Pending, PlaneReach::Pending, PlaneReach::Done];
    due_closure(&s).await;
    assert_eq!(s.purge.run_due().await.unwrap(), 0, "waits on the plane");
    assert_eq!(s.fake.w().run.as_ref().unwrap().step, PurgeStep::DataPlane);
    assert_eq!(s.purge.run_due().await.unwrap(), 0);
    assert_eq!(s.purge.run_due().await.unwrap(), 1);
    let w = s.fake.w();
    assert_eq!(w.workspace_requests.len(), 3, "asked again on each pass");
    let run = w.run.as_ref().unwrap();
    assert_eq!(run.step, PurgeStep::Done);
    assert!(
        !run.report
            .data_plane
            .left
            .iter()
            .any(|l| l.starts_with("serving:")),
        "{:?}",
        run.report.data_plane.left
    );
}
