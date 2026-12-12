use super::super::settings::{RawSettings, RawTask, TaskKind};
use super::*;

fn task(key: &str, deps: &[&str], run_if: Option<&str>) -> RawTask {
    RawTask {
        key: key.into(),
        kind: "sql".into(),
        depends_on: deps.iter().map(|d| d.to_string()).collect(),
        run_if: run_if.map(String::from),
        sql: Some("SELECT 1".into()),
        catalog: Some("c".into()),
        ..Default::default()
    }
}

fn settings(tasks: Vec<RawTask>, max_concurrent: i64) -> WorkflowSettings {
    RawSettings {
        name: "w".into(),
        tasks,
        max_concurrent_runs: Some(max_concurrent),
        ..Default::default()
    }
    .parse()
    .unwrap()
}

fn run_of(s: WorkflowSettings) -> WorkflowRun {
    let new = NewRun {
        id: Uuid::nil(),
        workflow_id: Uuid::nil(),
        workspace_id: Uuid::nil(),
        trigger: TriggerKind::Manual,
        parameters: BTreeMap::new(),
        run_as: "alice".into(),
        owner: "alice".into(),
        settings: s,
        parent: None,
        depth: 0,
    };
    WorkflowRun::new(new, 0, Utc::now())
}

/// Start every task the run says to start, skip the others; returns the started keys.
fn step(run: &mut WorkflowRun, now: DateTime<Utc>) -> Vec<String> {
    let mut started = Vec::new();
    loop {
        let decisions = run.decisions(now);
        if decisions.is_empty() {
            return started;
        }
        for d in decisions {
            match d {
                Decision::Start(k) => {
                    run.mark_started(&k, Started::Job(Uuid::new_v4()), now);
                    started.push(k);
                }
                Decision::Skip(k) => run.skip(&k, now),
            }
        }
    }
}

fn state(run: &WorkflowRun, key: &str) -> RunState {
    run.task_run(key).unwrap().state
}

// covers("AC-WF-01")
#[test]
fn tasks_start_in_dependency_order_and_failures_stop_downstream() {
    let s = settings(
        vec![
            task("extract", &[], None),
            task("load", &["extract"], None),
            task("report", &["load"], None),
            task("cleanup", &["load"], Some("all_done")),
            task("alert", &["load"], Some("at_least_one_failed")),
        ],
        1,
    );
    let mut run = run_of(s);
    let now = Utc::now();
    assert_eq!(step(&mut run, now), ["extract"]);
    assert_eq!(run.state, RunState::Running);
    run.observe("extract", Outcome::Succeeded, now);
    assert_eq!(step(&mut run, now), ["load"]);
    run.observe("load", Outcome::Failed("boom".into()), now);
    let started = step(&mut run, now);
    assert_eq!(started, ["cleanup", "alert"]);
    assert_eq!(
        state(&run, "report"),
        RunState::Skipped,
        "a failed dependency stops it"
    );
    run.observe("cleanup", Outcome::Succeeded, now);
    run.observe("alert", Outcome::Succeeded, now);
    assert!(run.finish_if_done(now));
    assert_eq!(run.state, RunState::Failed);
}

// covers("AC-WF-01")
#[test]
fn repair_reruns_failed_tasks_and_their_downstream_only() {
    let s = settings(
        vec![
            task("a", &[], None),
            task("b", &["a"], None),
            task("c", &["b"], None),
            task("d", &[], None),
        ],
        1,
    );
    let mut run = run_of(s);
    let now = Utc::now();
    step(&mut run, now);
    run.observe("a", Outcome::Succeeded, now);
    run.observe("d", Outcome::Succeeded, now);
    step(&mut run, now);
    run.observe("b", Outcome::Failed("x".into()), now);
    step(&mut run, now);
    assert!(run.finish_if_done(now));
    assert!(run.repair(&["zz".into()]).is_err());
    let rerun: Vec<String> = run.repair(&[]).unwrap().into_iter().collect();
    assert_eq!(rerun, ["b", "c"]);
    assert_eq!((run.attempt, run.state), (2, RunState::Queued));
    assert_eq!(state(&run, "a"), RunState::Succeeded, "untouched");
    assert_eq!(step(&mut run, now), ["b"]);
    assert!(run.repair(&[]).is_err(), "an active run is not repaired");
}

#[test]
fn retries_wait_their_delay_and_stop_at_max_retries() {
    let mut t = task("a", &[], None);
    t.max_retries = Some(1);
    t.retry_delay_seconds = Some(30);
    t.timeout_seconds = Some(10);
    let mut run = run_of(settings(vec![t], 1));
    let now = Utc::now();
    step(&mut run, now);
    assert!(!run.timed_out("a", now + Duration::seconds(9)));
    assert!(run.timed_out("a", now + Duration::seconds(10)));
    run.observe("a", Outcome::TimedOut, now);
    assert_eq!(state(&run, "a"), RunState::Queued);
    assert!(
        step(&mut run, now + Duration::seconds(29)).is_empty(),
        "retry delay"
    );
    assert_eq!(step(&mut run, now + Duration::seconds(30)), ["a"]);
    assert_eq!(run.task_run("a").unwrap().attempt, 2);
    run.observe("a", Outcome::Failed("again".into()), now);
    assert_eq!(state(&run, "a"), RunState::Failed, "retries exhausted");
}

#[test]
fn past_max_concurrent_runs_a_run_is_skipped() {
    let s = settings(vec![task("a", &[], None)], 2);
    let new = |id| NewRun {
        id,
        workflow_id: Uuid::nil(),
        workspace_id: Uuid::nil(),
        trigger: TriggerKind::Cron,
        parameters: BTreeMap::new(),
        run_as: "a".into(),
        owner: "a".into(),
        settings: s.clone(),
        parent: None,
        depth: 0,
    };
    assert_eq!(
        WorkflowRun::new(new(Uuid::nil()), 1, Utc::now()).state,
        RunState::Queued
    );
    let skipped = WorkflowRun::new(new(Uuid::nil()), 2, Utc::now());
    assert_eq!(skipped.state, RunState::Skipped);
    assert!(skipped.tasks.is_empty() && skipped.ended_at.is_some());
}

#[test]
fn cancel_stops_running_work_and_never_starts_the_rest() {
    let s = settings(vec![task("a", &[], None), task("b", &["a"], None)], 1);
    let mut run = run_of(s);
    let now = Utc::now();
    step(&mut run, now);
    let job = run.task_run("a").unwrap().job_id.unwrap();
    assert_eq!(run.cancel(now), [Stop::Job(job)]);
    assert_eq!(
        (state(&run, "a"), state(&run, "b"), run.state),
        (
            RunState::Cancelled,
            RunState::Cancelled,
            RunState::Cancelled
        )
    );
    assert!(run.decisions(now).is_empty());
    assert!(run.cancel(now).is_empty(), "idempotent");
}

#[test]
fn a_start_that_never_recorded_its_job_is_lost() {
    let mut run = run_of(settings(vec![task("a", &[], None)], 1));
    let now = Utc::now();
    run.mark_started("a", Started::Pending, now);
    assert!(!run.lost("a", now + Duration::seconds(10)));
    assert!(run.lost("a", now + Duration::seconds(STARTING_GRACE_SECS)));
    run.attach_job("a", Uuid::nil());
    assert!(!run.lost("a", now + Duration::seconds(STARTING_GRACE_SECS)));
}

#[test]
fn run_states_parse() {
    for s in RunState::ALL {
        assert_eq!(RunState::parse(s.as_str()).unwrap(), s);
    }
    assert_eq!(
        TaskKind::parse("run_workflow").unwrap(),
        TaskKind::RunWorkflow
    );
}
