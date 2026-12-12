//! Phase-7 exit criteria (architecture rollout.phase_7): AC-WF-01..03 in
//! saas, hybrid and byoc, and workflow and task runs reaching
//! system.lakeflow.job_runs. Tasks run as real sql jobs on the mode's agent.
//!
//! Per mode:
//! - DAG: a -> b (fails: reads a table that does not exist yet) -> c
//!   (all_succeeded: never starts) and d (run_if all_done: runs). After the
//!   missing table is created, repair re-runs exactly b, c and d.
//! - run-as: a CAN_MANAGE_RUN member triggers the owner's workflow, whose
//!   task reads a table only the owner may read and runs as the owner; the
//!   member cannot change run-as, tasks or schedule, but cancels a run, and
//!   the cancel takes the running task's job and the tasks below it.
//! - triggers: a cron workflow (every 5 s, in a named timezone) runs on its
//!   slots, a paused one runs none, and on resume the missed slots run once;
//!   a table_update workflow runs after a commit to its table.

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::lake::{WORKFLOWS, expect, finished, task, workflow_path};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::metastore::use_system_export;
use lake_e2e::harness::phase5::{EXPORT_LAG_MS, JOB_WAIT, text, wait_exported};
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::system::JOB_RUNS;
use lake_e2e::harness::tenancy::FIRST_ADMIN;
use lake_e2e::harness::{Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const OWNER: &str = "e2e_wf_owner";
const RUNNER: &str = "e2e_wf_runner";
const RUN_WAIT: Duration = Duration::from_secs(240);
/// A query that keeps a worker busy long enough to be cancelled.
const LONG: &str = "SELECT count(*) FROM range(100000000) a, range(1000) b";

fn sql_task(key: &str, deps: &[&str], sql: &str, catalog: &str) -> Value {
    json!({ "key": key, "kind": "sql", "depends_on": deps, "sql": sql, "catalog": catalog })
}

fn settings(name: &str, tasks: Vec<Value>) -> Value {
    json!({ "name": name, "tasks": tasks })
}

async fn create(api: &Api, body: Value) -> Result<Value> {
    expect("createWorkflow", api.post(WORKFLOWS, body).await?, 201)
}

async fn wait_done(api: &Api, wf: &str, run: &str) -> Result<Value> {
    api.wait_run(wf, run, RUN_WAIT, |r| finished(&r["state"]))
        .await
}

fn state(run: &Value, key: &str) -> String {
    task(run, key)["state"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn job_of(run: &Value, key: &str) -> Option<String> {
    task(run, key)["job_id"].as_str().map(String::from)
}

/// AC-WF-01: dependency order, a failed dependency, repair.
async fn dag(site: &Site, sb: &Sandbox) -> Result<(String, String)> {
    let owner = site.user(OWNER);
    let (src, missing) = (unique("src"), unique("missing"));
    let s = &sb.schema;
    let c = &sb.catalog;
    let tasks = vec![
        sql_task(
            "a",
            &[],
            &format!("CREATE TABLE lake.{s}.{src} (id INTEGER)"),
            c,
        ),
        sql_task(
            "b",
            &["a"],
            &format!("INSERT INTO lake.{s}.{src} SELECT id FROM lake.{s}.{missing}"),
            c,
        ),
        sql_task("c", &["b"], "SELECT 1", c),
        json!({ "key": "d", "kind": "sql", "depends_on": ["b"], "run_if": "all_done",
                "sql": "SELECT 2", "catalog": c }),
    ];
    let wf = create(&owner, settings(&unique("dag"), tasks)).await?;
    let id = text(&wf, "id")?.to_string();
    let run = owner.run_workflow(&id).await?;
    let run_id = text(&run, "run_id")?.to_string();
    let first = wait_done(&owner, &id, &run_id).await?;
    ensure!(first["state"] == json!("failed"), "{first}");
    ensure!(
        state(&first, "a") == "succeeded" && state(&first, "b") == "failed",
        "{first}"
    );
    ensure!(job_of(&first, "c").is_none(), "c must not start: {first}");
    ensure!(
        state(&first, "d") == "succeeded",
        "run_if all_done: {first}"
    );
    let a = owner
        .get_job(&job_of(&first, "a").context("a's job")?)
        .await?;
    let b = owner
        .get_job(&job_of(&first, "b").context("b's job")?)
        .await?;
    ensure!(
        b["created_at"].as_i64() >= a["finished_at"].as_i64(),
        "b started before a finished: {a} {b}"
    );
    repair(site, sb, (&id, &run_id), &first, &missing).await?;
    Ok((id, run_id))
}

/// Repair after the cause is fixed: exactly the failed task and the tasks
/// below it run again.
async fn repair(
    site: &Site,
    sb: &Sandbox,
    (id, run_id): (&str, &str),
    first: &Value,
    missing: &str,
) -> Result<()> {
    let owner = site.user(OWNER);
    let (s, c) = (&sb.schema, &sb.catalog);
    site.sql_ok(
        OWNER,
        c,
        &format!("CREATE TABLE lake.{s}.{missing} (id INTEGER)"),
    )
    .await?;
    let path = workflow_path(id, &format!("/runs/{run_id}/repair"));
    let (status, v) = owner.post(&path, json!({})).await?;
    ensure!((200..300).contains(&status), "repair: HTTP {status} {v}");
    let repaired = owner
        .wait_run(id, run_id, RUN_WAIT, |r| {
            r["attempt"].as_i64() == Some(2) && finished(&r["state"])
        })
        .await?;
    ensure!(repaired["state"] == json!("succeeded"), "{repaired}");
    ensure!(
        job_of(&repaired, "a") == job_of(first, "a"),
        "a re-ran: {repaired}"
    );
    for key in ["b", "c", "d"] {
        ensure!(state(&repaired, key) == "succeeded", "{key}: {repaired}");
    }
    ensure!(job_of(&repaired, "b") != job_of(first, "b"), "{repaired}");
    ensure!(job_of(&repaired, "d") != job_of(first, "d"), "{repaired}");
    Ok(())
}

/// AC-WF-03: run-as, CAN_MANAGE_RUN, cancel of a run tree.
async fn run_as(site: &Site, sb: &Sandbox, table: &str) -> Result<()> {
    let owner = site.user(OWNER);
    let runner = site.user(RUNNER);
    let c = &sb.catalog;
    let read = format!("SELECT count(*) FROM lake.{}.{table}", sb.schema);
    let body = settings(&unique("asowner"), vec![sql_task("read", &[], &read, c)]);
    let wf = create(&owner, body.clone()).await?;
    let id = text(&wf, "id")?.to_string();
    ensure!(wf["run_as"] == json!(OWNER), "{wf}");
    let (s, _) = runner.post(&workflow_path(&id, "/runs"), json!({})).await?;
    ensure!(s == 403, "no level yet: HTTP {s}");
    let grant = json!({ "changes": [{ "principal": RUNNER, "add": ["CAN_MANAGE_RUN"] }] });
    expect(
        "updateWorkflowPermissions",
        owner
            .patch(&workflow_path(&id, "/permissions"), grant)
            .await?,
        200,
    )?;
    let run = runner.run_workflow(&id).await?;
    let run_id = text(&run, "run_id")?.to_string();
    let done = wait_done(&owner, &id, &run_id).await?;
    ensure!(done["state"] == json!("succeeded"), "{done}");
    ensure!(done["run_as"] == json!(OWNER), "{done}");
    let job = owner
        .get_job(&job_of(&done, "read").context("job")?)
        .await?;
    ensure!(
        job["run_as"] == json!(OWNER),
        "the task runs as run-as: {job}"
    );

    let mut changed = body.clone();
    changed["run_as"] = json!(RUNNER);
    let (s, v) = runner.put(&workflow_path(&id, ""), changed).await?;
    ensure!(s == 403, "CAN_MANAGE_RUN changes no run-as: HTTP {s} {v}");
    let mut tasks = body.clone();
    tasks["tasks"] = json!([sql_task("other", &[], "SELECT 1", c)]);
    let (s, v) = runner.put(&workflow_path(&id, ""), tasks).await?;
    ensure!(s == 403, "CAN_MANAGE_RUN changes no task: HTTP {s} {v}");
    let (s, v) = runner
        .post(&workflow_path(&id, "/pause"), json!({ "paused": true }))
        .await?;
    ensure!(s == 403, "CAN_MANAGE_RUN changes no schedule: HTTP {s} {v}");
    Ok(())
}

/// AC-WF-03: a CAN_MANAGE_RUN holder cancels a run tree.
async fn cancel_tree(site: &Site, sb: &Sandbox) -> Result<()> {
    let owner = site.user(OWNER);
    let runner = site.user(RUNNER);
    let c = &sb.catalog;
    let tree = vec![
        sql_task("long", &[], LONG, c),
        sql_task("after", &["long"], "SELECT 1", c),
    ];
    let wf = create(&owner, settings(&unique("cancel"), tree)).await?;
    let id = text(&wf, "id")?.to_string();
    let grant = json!({ "changes": [{ "principal": RUNNER, "add": ["CAN_MANAGE_RUN"] }] });
    owner
        .patch(&workflow_path(&id, "/permissions"), grant)
        .await?;
    let run = runner.run_workflow(&id).await?;
    let run_id = text(&run, "run_id")?.to_string();
    let running = owner
        .wait_run(&id, &run_id, RUN_WAIT, |r| {
            task(r, "long")["state"] == json!("running")
        })
        .await?;
    let long_job = job_of(&running, "long").context("long job")?;
    let path = workflow_path(&id, &format!("/runs/{run_id}/cancel"));
    let (s, v) = runner.post(&path, json!({})).await?;
    ensure!((200..300).contains(&s), "cancelWorkflowRun: HTTP {s} {v}");
    let cancelled = wait_done(&owner, &id, &run_id).await?;
    ensure!(cancelled["state"] == json!("cancelled"), "{cancelled}");
    ensure!(job_of(&cancelled, "after").is_none(), "{cancelled}");
    let job = owner.wait_job_done(&long_job, JOB_WAIT).await?;
    ensure!(job["status"] == json!("cancelled"), "the task's job: {job}");
    Ok(())
}

/// Runs of `wf` started by `trigger`.
async fn runs_by(api: &Api, wf: &str, trigger: &str) -> Result<Vec<Value>> {
    let all = api.workflow_runs(wf).await?;
    Ok(all
        .into_iter()
        .filter(|r| r["trigger"] == json!(trigger))
        .collect())
}

async fn wait_runs(api: &Api, wf: &str, trigger: &str, n: usize) -> Result<Vec<Value>> {
    let deadline = Instant::now() + RUN_WAIT;
    loop {
        let runs = runs_by(api, wf, trigger).await?;
        if runs.len() >= n {
            return Ok(runs);
        }
        ensure!(
            Instant::now() < deadline,
            "{n} {trigger} runs never came: {runs:?}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Sleeps until the wall clock is `offset_ms` past a multiple of `slot_ms`.
async fn align(slot_ms: i64, offset_ms: i64) {
    let now = chrono::Utc::now().timestamp_millis();
    let wait = (offset_ms - now.rem_euclid(slot_ms)).rem_euclid(slot_ms);
    tokio::time::sleep(Duration::from_millis(u64::try_from(wait).unwrap_or(0))).await;
}

/// AC-WF-02 (pausing stands in for a scheduler outage: the missed slots of
/// both run once) and the table_update trigger.
async fn cron(site: &Site, sb: &Sandbox) -> Result<()> {
    let owner = site.user(OWNER);
    let c = &sb.catalog;
    let mut daily = settings(&unique("daily"), vec![sql_task("t", &[], "SELECT 1", c)]);
    daily["trigger"] =
        json!({ "kind": "cron", "cron": "0 0 9 * * ?", "timezone": "Asia/Ho_Chi_Minh" });
    let wf = create(&owner, daily).await?;
    let next = owner.get_ok(&workflow_path(text(&wf, "id")?, "")).await?;
    let at = next["next_run_at"].as_i64().context("next_run_at")?;
    let utc = chrono::DateTime::from_timestamp_millis(at).context("time")?;
    ensure!(
        utc.format("%H:%M:%S").to_string() == "02:00:00",
        "09:00 in +07: {next}"
    );

    let mut cron = settings(&unique("cron"), vec![sql_task("t", &[], "SELECT 1", c)]);
    cron["trigger"] =
        json!({ "kind": "cron", "cron": "*/5 * * * * ?", "timezone": "Europe/Berlin" });
    let wf = create(&owner, cron).await?;
    let id = text(&wf, "id")?.to_string();
    wait_runs(&owner, &id, "cron", 2).await?;
    let pause_path = workflow_path(&id, "/pause");
    let pause = |p: bool| owner.post(&pause_path, json!({ "paused": p }));
    expect("pause", pause(true).await?, 200)?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let paused = runs_by(&owner, &id, "cron").await?.len();
    // Three slots go by.
    tokio::time::sleep(Duration::from_secs(16)).await;
    let still = runs_by(&owner, &id, "cron").await?.len();
    ensure!(
        still == paused,
        "a paused workflow ran: {paused} -> {still}"
    );
    // Resume just after a slot: the next regular one is ~4.5 s away, so
    // what runs in the next 3.5 s is the catch-up, once.
    align(5_000, 300).await;
    expect("resume", pause(false).await?, 200)?;
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    let resumed = runs_by(&owner, &id, "cron").await?.len();
    ensure!(
        resumed == still + 1,
        "missed slots run once: {still} -> {resumed}"
    );
    expect("pause again", pause(true).await?, 200)?;

    Ok(())
}

/// The table_update trigger: a run after a commit to the watched table.
async fn table_update(site: &Site, sb: &Sandbox) -> Result<()> {
    let owner = site.user(OWNER);
    let c = &sb.catalog;
    let table = unique("watched");
    let full = format!("lake.{}.{table}", sb.schema);
    site.sql_ok(OWNER, c, &format!("CREATE TABLE {full} (id INTEGER)"))
        .await?;
    let mut watch = settings(&unique("onupdate"), vec![sql_task("t", &[], "SELECT 1", c)]);
    watch["trigger"] = json!({ "kind": "table_update",
        "tables": [format!("{c}.{}.{table}", sb.schema)], "min_interval_seconds": 0 });
    let wf = create(&owner, watch).await?;
    let id = text(&wf, "id")?.to_string();
    tokio::time::sleep(Duration::from_secs(5)).await;
    ensure!(
        runs_by(&owner, &id, "table_update").await?.is_empty(),
        "no commit yet"
    );
    site.sql_ok(OWNER, c, &format!("INSERT INTO {full} VALUES (1)"))
        .await?;
    let runs = wait_runs(&owner, &id, "table_update", 1).await?;
    let run_id = text(&runs[0], "run_id")?.to_string();
    let done = wait_done(&owner, &id, &run_id).await?;
    ensure!(done["state"] == json!("succeeded"), "{done}");
    Ok(())
}

/// The DAG's run and its task runs reach system.lakeflow.job_runs.
async fn job_runs_exported(site: &Site, wf: &str, run: &str) -> Result<()> {
    let admin = site.tenant.admin();
    let after = chrono::Utc::now().timestamp_millis() + EXPORT_LAG_MS;
    wait_exported(&admin, &[JOB_RUNS], after).await?;
    // The system catalog is owned by `system`: the admin reads by grant.
    admin
        .grant("catalog", "system", FIRST_ADMIN, &["USE CATALOG"])
        .await?;
    admin
        .grant("schema", "system.lakeflow", FIRST_ADMIN, &["USE SCHEMA"])
        .await?;
    let table = format!("system.{JOB_RUNS}");
    admin
        .grant("table", &table, FIRST_ADMIN, &["SELECT"])
        .await?;
    let sql = format!(
        "SELECT * FROM lake.{JOB_RUNS} WHERE workflow_id = '{wf}' AND workflow_run_id = '{run}'"
    );
    let job = site.sql_ok(FIRST_ADMIN, "system", &sql).await?;
    let n = job["result"]["row_counts"][0].as_u64().unwrap_or(0);
    // One row per job the run produced: a, b and d, then b, c and d again
    // by the repair; the jobs a repair replaced keep their link.
    ensure!(n == 6, "{n} task jobs exported: {job}");
    Ok(())
}

async fn suite(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    use_system_export()?;
    let stack = Stack::up()?;
    let opts = SiteOptions {
        members: vec![OWNER.into(), RUNNER.into()],
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, mode, opts).await?;
    let sb = site.sandbox(OWNER, &[]).await?;
    let (wf, run) = dag(&site, &sb).await?;
    let private = unique("private");
    let full = format!("lake.{}.{private}", sb.schema);
    site.sql_ok(
        OWNER,
        &sb.catalog,
        &format!("CREATE TABLE {full} (id INTEGER)"),
    )
    .await?;
    run_as(&site, &sb, &private).await?;
    cancel_tree(&site, &sb).await?;
    cron(&site, &sb).await?;
    table_update(&site, &sb).await?;
    job_runs_exported(&site, &wf, &run).await?;
    Ok(())
}

// covers("AC-WF-01")
// covers("AC-WF-02")
// covers("AC-WF-03")
#[tokio::test]
async fn workflows_run_repair_trigger_and_cancel_in_saas() {
    suite(SiteMode::Saas).await.unwrap();
}

// covers("AC-WF-01")
// covers("AC-WF-02")
// covers("AC-WF-03")
#[tokio::test]
async fn workflows_run_repair_trigger_and_cancel_in_hybrid() {
    suite(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-WF-01")
// covers("AC-WF-02")
// covers("AC-WF-03")
#[tokio::test]
async fn workflows_run_repair_trigger_and_cancel_in_byoc() {
    suite(SiteMode::Byoc).await.unwrap();
}
