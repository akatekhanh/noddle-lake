//! Workflows over the fakes: the recording drivers, and the run engine end
//! to end (jobs finished by hand, as an agent would report them).

use std::collections::BTreeMap;

use chrono::Duration;
use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use crate::domain::JobStatus;
use crate::domain::workflow::{
    RawParameter, RawSettings, RawTask, RawTrigger, RunState, TriggerKind, WorkflowRun,
};
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::{AppError, PageRequest};
use lake_kernel::domain::Principal;

type Outcome = Option<Result<(), AppError>>;

pub(super) fn sql_task(key: &str, deps: &[&str]) -> RawTask {
    RawTask {
        key: key.into(),
        kind: "sql".into(),
        depends_on: deps.iter().map(|d| (*d).to_string()).collect(),
        sql: Some(format!("SELECT {key}, :day")),
        catalog: Some("c".into()),
        ..Default::default()
    }
}

pub(super) fn settings(name: &str, tasks: Vec<RawTask>) -> RawSettings {
    RawSettings {
        name: name.into(),
        tasks,
        parameters: vec![RawParameter {
            name: "day".into(),
            ty: "date".into(),
            default: Some("2026-12-11".into()),
        }],
        ..Default::default()
    }
}

/// Workflows the recording drivers use.
pub struct SeededWorkflows {
    pub workflow: String,
    pub spare: String,
    /// A running run (to cancel).
    pub active: String,
    /// A failed run (to repair).
    pub failed: String,
}

/// A run of `workflow` recorded straight into the fakes.
fn insert_run(h: &Harness, workflow: Uuid, state: RunState) -> String {
    let mut mem = h.mem.lock().unwrap();
    let wf = mem
        .workflows
        .defs
        .iter()
        .find(|w| w.id == workflow)
        .unwrap()
        .clone();
    let mut run = WorkflowRun::new(
        crate::domain::workflow::NewRun {
            id: Uuid::new_v4(),
            workflow_id: wf.id,
            workspace_id: wf.workspace_id,
            trigger: TriggerKind::Manual,
            parameters: BTreeMap::new(),
            run_as: wf.run_as.clone(),
            owner: wf.owner.clone(),
            settings: wf.settings.clone(),
            parent: None,
            depth: 0,
        },
        0,
        chrono::Utc::now(),
    );
    run.state = state;
    for t in &mut run.tasks {
        t.state = state;
    }
    let id = run.id.to_string();
    mem.workflows.runs.push(run);
    id
}

pub async fn seed_workflows(h: &Harness) -> SeededWorkflows {
    let admin = int("admin");
    let s = &h.services.workflows;
    let wf = s
        .create(&admin, settings("wf-1", vec![sql_task("a", &[])]))
        .await
        .unwrap();
    let spare = s
        .create(&admin, settings("wf-2", vec![sql_task("a", &[])]))
        .await
        .unwrap();
    let id = wf.workflow.id;
    SeededWorkflows {
        workflow: id.to_string(),
        spare: spare.workflow.id.to_string(),
        active: insert_run(h, id, RunState::Running),
        failed: insert_run(h, id, RunState::Failed),
    }
}

/// Drivers of the workflow operations for the recording test.
pub async fn drive_workflows(h: &Harness, op: &str, p: &Principal, w: &SeededWorkflows) -> Outcome {
    let s = &h.services.workflows;
    let id = w.workflow.as_str();
    let view_bob = vec![RawChange {
        principal: "bob".into(),
        add: vec!["CAN_VIEW".into()],
        remove: vec![],
    }];
    Some(match op {
        "listWorkflows" => s.list(p, PageRequest::default()).await.map(drop),
        "createWorkflow" => s
            .create(p, settings("wf-9", vec![sql_task("a", &[])]))
            .await
            .map(drop),
        "getWorkflow" => s.get(p, id).await.map(drop),
        "updateWorkflow" => s
            .update(p, id, settings("wf-1", vec![sql_task("a", &[])]))
            .await
            .map(drop),
        "deleteWorkflow" => s.delete(p, &w.spare).await,
        "getWorkflowPermissions" => s.get_permissions(p, id).await.map(drop),
        "updateWorkflowPermissions" => s.update_permissions(p, id, view_bob).await.map(drop),
        "setWorkflowPaused" => s.set_paused(p, id, false).await.map(drop),
        "listWorkflowRuns" => s.list_runs(p, id, Default::default()).await.map(drop),
        "runWorkflow" => s.run(p, id, BTreeMap::new()).await.map(drop),
        "getWorkflowRun" => s.get_run(p, id, &w.active).await.map(drop),
        "cancelWorkflowRun" => s.cancel_run(p, id, &w.active).await.map(drop),
        "repairWorkflowRun" => s.repair_run(p, id, &w.failed, vec![]).await.map(drop),
        _ => return None,
    })
}

fn run_of(h: &Harness, run: Uuid) -> WorkflowRun {
    let mem = h.mem.lock().unwrap();
    mem.workflows
        .runs
        .iter()
        .find(|r| r.id == run)
        .unwrap()
        .clone()
}

fn task_state(h: &Harness, run: Uuid, key: &str) -> RunState {
    run_of(h, run).task_run(key).unwrap().state
}

/// Finish the job of a running task as an agent would.
fn finish_job(h: &Harness, run: Uuid, key: &str, status: JobStatus) -> String {
    let job_id = run_of(h, run).task_run(key).unwrap().job_id.unwrap();
    let mut mem = h.mem.lock().unwrap();
    let job = mem.jobs.iter_mut().find(|j| j.id == job_id).unwrap();
    job.status = status;
    job.error = (status == JobStatus::Failed).then(|| "boom".into());
    job.payload["sql"].as_str().unwrap().to_string()
}

async fn tick(h: &Harness) {
    h.services.workflows.tick().await.unwrap();
}

/// a -> (b, c); d runs only when one of b, c failed.
fn diamond() -> RawSettings {
    let mut d = sql_task("d", &["b", "c"]);
    d.run_if = Some("at_least_one_failed".into());
    settings(
        "diamond",
        vec![
            sql_task("a", &[]),
            sql_task("b", &["a"]),
            sql_task("c", &["a"]),
            d,
        ],
    )
}

// covers("AC-WF-01")
#[tokio::test]
async fn tasks_run_as_jobs_in_dependency_order_and_repair_reruns_failures() {
    let h = harness();
    let admin = int("admin");
    let s = &h.services.workflows;
    let wf = s.create(&admin, diamond()).await.unwrap();
    let id = wf.workflow.id.to_string();
    let run = s.run(&admin, &id, BTreeMap::new()).await.unwrap().id;
    tick(&h).await;
    assert_eq!(task_state(&h, run, "a"), RunState::Running);
    assert_eq!(task_state(&h, run, "b"), RunState::Queued);
    let sql = finish_job(&h, run, "a", JobStatus::Succeeded);
    assert_eq!(
        sql, "SELECT a, DATE '2026-12-11'",
        "parameters bind as literals"
    );
    tick(&h).await;
    assert_eq!(task_state(&h, run, "a"), RunState::Succeeded);
    finish_job(&h, run, "b", JobStatus::Succeeded);
    finish_job(&h, run, "c", JobStatus::Failed);
    tick(&h).await;
    // d's run_if holds (c failed); it runs and succeeds; the run still failed.
    finish_job(&h, run, "d", JobStatus::Succeeded);
    tick(&h).await;
    let done = run_of(&h, run);
    assert_eq!(done.state, RunState::Failed);
    assert_eq!(task_state(&h, run, "c"), RunState::Failed);
    let repaired = s
        .repair_run(&admin, &id, &run.to_string(), vec![])
        .await
        .unwrap();
    assert_eq!(repaired.attempt, 2);
    let again: Vec<&str> = repaired
        .tasks
        .iter()
        .filter(|t| t.state == RunState::Queued)
        .map(|t| t.task_key.as_str())
        .collect();
    assert_eq!(again, ["c", "d"], "only the failed task and its downstream");
    tick(&h).await;
    finish_job(&h, run, "c", JobStatus::Succeeded);
    tick(&h).await;
    // Now nothing failed: d's at_least_one_failed no longer holds.
    assert_eq!(task_state(&h, run, "d"), RunState::Skipped);
    assert_eq!(run_of(&h, run).state, RunState::Succeeded);
}

#[tokio::test]
async fn a_failed_dependency_blocks_downstream_and_retries_wait_their_delay() {
    let h = harness();
    let admin = int("admin");
    let s = &h.services.workflows;
    let mut a = sql_task("a", &[]);
    a.max_retries = Some(1);
    a.retry_delay_seconds = Some(30);
    let wf = s
        .create(&admin, settings("retry", vec![a, sql_task("b", &["a"])]))
        .await
        .unwrap();
    let id = wf.workflow.id.to_string();
    let run = s.run(&admin, &id, BTreeMap::new()).await.unwrap().id;
    tick(&h).await;
    finish_job(&h, run, "a", JobStatus::Failed);
    tick(&h).await;
    assert_eq!(
        task_state(&h, run, "a"),
        RunState::Queued,
        "waits for its retry delay"
    );
    *h.clock.0.lock().unwrap() += Duration::seconds(31);
    tick(&h).await;
    assert_eq!(run_of(&h, run).task_run("a").unwrap().attempt, 2);
    finish_job(&h, run, "a", JobStatus::Failed);
    tick(&h).await;
    let done = run_of(&h, run);
    assert_eq!(done.state, RunState::Failed);
    assert_eq!(task_state(&h, run, "b"), RunState::Skipped);
}

#[tokio::test]
async fn a_timed_out_task_cancels_its_job_and_cancel_stops_the_run() {
    let h = harness();
    let admin = int("admin");
    let s = &h.services.workflows;
    let mut a = sql_task("a", &[]);
    a.timeout_seconds = Some(60);
    let wf = s
        .create(&admin, settings("slow", vec![a, sql_task("b", &[])]))
        .await
        .unwrap();
    let id = wf.workflow.id.to_string();
    let run = s.run(&admin, &id, BTreeMap::new()).await.unwrap().id;
    tick(&h).await;
    let job_a = run_of(&h, run).task_run("a").unwrap().job_id.unwrap();
    let job_b = run_of(&h, run).task_run("b").unwrap().job_id.unwrap();
    *h.clock.0.lock().unwrap() += Duration::seconds(61);
    tick(&h).await;
    assert_eq!(task_state(&h, run, "a"), RunState::Failed);
    let status = |job: Uuid| {
        h.mem
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|j| j.id == job)
            .unwrap()
            .status
    };
    assert_eq!(status(job_a), JobStatus::Cancelled);
    let cancelled = s.cancel_run(&admin, &id, &run.to_string()).await.unwrap();
    assert_eq!(cancelled.state, RunState::Cancelled);
    assert_eq!(status(job_b), JobStatus::Cancelled);
}

#[tokio::test]
async fn past_max_concurrent_runs_a_run_is_recorded_as_skipped() {
    let h = harness();
    let admin = int("admin");
    let s = &h.services.workflows;
    let wf = s
        .create(&admin, settings("one", vec![sql_task("a", &[])]))
        .await
        .unwrap();
    let id = wf.workflow.id.to_string();
    let first = s.run(&admin, &id, BTreeMap::new()).await.unwrap();
    let second = s.run(&admin, &id, BTreeMap::new()).await.unwrap();
    assert_eq!(first.state, RunState::Queued);
    assert_eq!(second.state, RunState::Skipped);
    let (runs, _) = s.list_runs(&admin, &id, Default::default()).await.unwrap();
    assert_eq!(runs.len(), 2);
}

// covers("AC-WF-03")
#[tokio::test]
async fn can_manage_run_runs_and_cancels_but_cannot_edit() {
    let h = harness();
    let admin = int("admin");
    let s = &h.services.workflows;
    let wf = s
        .create(&admin, settings("acl", vec![sql_task("a", &[])]))
        .await
        .unwrap();
    let id = wf.workflow.id.to_string();
    let object = format!("workflow:{id}");
    h.authz
        .denied_on
        .lock()
        .unwrap()
        .push(("can_manage".into(), object.clone()));
    let runner = ext("runner");
    let run = s.run(&runner, &id, BTreeMap::new()).await.unwrap();
    tick(&h).await;
    s.cancel_run(&runner, &id, &run.id.to_string())
        .await
        .unwrap();
    let edit = s
        .update(&runner, &id, settings("acl", vec![sql_task("b", &[])]))
        .await;
    assert!(
        matches!(edit, Err(AppError::PermissionDenied(_))),
        "{edit:?}"
    );
    let pause = s.set_paused(&runner, &id, true).await;
    assert!(matches!(pause, Err(AppError::PermissionDenied(_))));
    // run_as: set only by its owner; another user needs WORKSPACE_ADMIN
    // (identity_objects.rules[1]).
    let mut mine = settings("acl", vec![sql_task("a", &[])]);
    mine.run_as = Some("runner".into());
    h.authz.denied_on.lock().unwrap().clear();
    let refused = s.update(&runner, &id, mine.clone()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
    mine.run_as = Some("someone".into());
    h.authz
        .denied
        .lock()
        .unwrap()
        .push("can_workspace_admin".into());
    let other = s.update(&admin, &id, mine).await;
    assert!(
        matches!(other, Err(AppError::PermissionDenied(_))),
        "{other:?}"
    );
    h.authz.denied.lock().unwrap().clear();
    // Every task job runs as the run-as and is linked to the workflow.
    let mem = h.mem.lock().unwrap();
    let job = mem
        .jobs
        .iter()
        .find(|j| j.status == JobStatus::Cancelled)
        .unwrap();
    assert_eq!(job.run_as, "admin");
    let link = format!("job:{}", job.id);
    assert!(mem.outbox.iter().any(|op| matches!(op,
        lake_kernel::domain::TupleOp::Write(t) if t.subject == object && t.relation == "workflow" && t.object == link)));
}

#[tokio::test]
async fn invalid_definitions_are_refused() {
    let h = harness();
    let admin = int("admin");
    let s = &h.services.workflows;
    let cycle = settings("cycle", vec![sql_task("a", &["b"]), sql_task("b", &["a"])]);
    assert!(matches!(
        s.create(&admin, cycle).await,
        Err(AppError::InvalidParameter(_))
    ));
    let mut cron = settings("cron", vec![sql_task("a", &[])]);
    cron.trigger = Some(RawTrigger {
        kind: "cron".into(),
        cron: Some("0 3 * * *".into()),
        timezone: Some("Mars/Olympus".into()),
        ..Default::default()
    });
    assert!(matches!(
        s.create(&admin, cron).await,
        Err(AppError::InvalidParameter(_))
    ));
    let mut other = ext("admin");
    other.name = "someone".into();
    let mut as_other = settings("as-other", vec![sql_task("a", &[])]);
    as_other.run_as = Some("admin".into());
    h.authz
        .denied
        .lock()
        .unwrap()
        .push("can_workspace_admin".into());
    assert!(
        s.create(&other, as_other).await.is_err(),
        "run_as another user needs WORKSPACE_ADMIN"
    );
}

// covers("AC-WF-02")
#[tokio::test]
async fn a_cron_workflow_fires_once_for_missed_slots_and_not_while_paused() {
    let h = harness();
    let admin = int("admin");
    let s = &h.services.workflows;
    let mut hourly = settings("hourly", vec![sql_task("a", &[])]);
    hourly.trigger = Some(RawTrigger {
        kind: "cron".into(),
        cron: Some("0 * * * *".into()),
        ..Default::default()
    });
    let wf = s.create(&admin, hourly).await.unwrap();
    let id = wf.workflow.id.to_string();
    assert!(wf.next_run_at.is_some());
    s.set_paused(&admin, &id, true).await.unwrap();
    *h.clock.0.lock().unwrap() += Duration::hours(3);
    tick(&h).await;
    assert!(
        s.list_runs(&admin, &id, Default::default())
            .await
            .unwrap()
            .0
            .is_empty()
    );
    s.set_paused(&admin, &id, false).await.unwrap();
    tick(&h).await;
    tick(&h).await;
    let (runs, _) = s.list_runs(&admin, &id, Default::default()).await.unwrap();
    assert_eq!(runs.len(), 1, "three missed slots fire once");
    assert_eq!(runs[0].trigger, TriggerKind::Cron);
}

#[tokio::test]
async fn the_recording_seed_covers_every_workflow_operation() {
    let h = harness();
    let ids = seed(&h).await;
    for op in ["getWorkflowRun", "cancelWorkflowRun", "repairWorkflowRun"] {
        drive_workflows(&h, op, &ext("eve"), &ids.workflows)
            .await
            .unwrap()
            .unwrap();
    }
}
