//! Workflows against the real stack (Postgres under RLS, OpenFGA, the
//! server's workflow engine): CRUD, the workflow ACL, a three-task run end
//! to end and its repair. Task jobs run on a compute of their own whose one
//! worker a placeholder job holds, so no agent of the dev stack claims
//! them; the test finishes them in the database as an agent would.

#![cfg(test)]

mod common;

use std::time::Duration;

use common::*;
use lake_kernel::domain::Tenant;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

const WORKFLOWS: &str = "/1.0/lake/workflows";

fn path(id: &str, rest: &str) -> String {
    format!("{WORKFLOWS}/{id}{rest}")
}

fn sql_task(key: &str, deps: &[&str], compute: Option<&str>) -> Value {
    json!({
        "key": key,
        "kind": "sql",
        "depends_on": deps,
        "sql": format!("SELECT '{key}' AS task, :day AS day"),
        "catalog": "c",
        "compute_id": compute,
    })
}

fn definition(name: &str, tasks: Vec<Value>) -> Value {
    json!({
        "name": name,
        "tasks": tasks,
        "parameters": [{ "name": "day", "type": "date", "default": "2026-12-11" }],
    })
}

async fn create(srv: &Server, token: &str, body: Value) -> Value {
    let (s, v) = srv.post(token, WORKFLOWS, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v
}

/// Run `sql` as the service role in the dev tenant (RLS applies).
async fn exec(srv: &Server, sql: &str, binds: &[Uuid]) -> u64 {
    let mut conn = PgConnection::connect(&srv.env.database_url).await.unwrap();
    let mut tx = conn.begin().await.unwrap();
    let dev = Tenant::dev();
    sqlx::query("SET LOCAL ROLE lake_app")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "SELECT set_config('lake.account_id', $1, true), set_config('lake.workspace_id', $2, true)",
    )
    .bind(dev.account_id.to_string())
    .bind(dev.workspace_id.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    let mut q = sqlx::query(sql);
    for b in binds {
        q = q.bind(*b);
    }
    let n = q.execute(&mut *tx).await.unwrap().rows_affected();
    tx.commit().await.unwrap();
    n
}

/// A managed job pool with one worker, held by a placeholder job.
async fn held_compute(srv: &Server, sfx: &str) -> (String, Uuid) {
    let body = json!({ "name": format!("wf-pool-{sfx}"), "engine": "duckdb", "kind": "job_pool", "max_workers": 1 });
    let (s, v) = srv.post(&admin(), "/1.0/lake/computes", body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let compute = v["id"].as_str().unwrap().to_string();
    let holder = Uuid::new_v4();
    let dev = Tenant::dev();
    let n = exec(
        srv,
        "INSERT INTO jobs (id, account_id, workspace_id, kind, status, owner, run_as, attempt, max_attempts, \
         claimed_by, lease_expires_at, compute_id) \
         VALUES ($1, $2, $3, 'transform', 'running', 'test', 'test', 1, 1, 'test-holder', now() + interval '1 hour', $4)",
        &[holder, dev.account_id, dev.workspace_id, Uuid::parse_str(&compute).unwrap()],
    )
    .await;
    assert_eq!(n, 1);
    (compute, holder)
}

/// Finish a task's job as its agent would.
async fn finish(srv: &Server, job: &str, status: &str) {
    let sql = format!(
        "UPDATE jobs SET status = '{status}', finished_at = now(), error = {} WHERE id = $1",
        if status == "failed" { "'boom'" } else { "NULL" }
    );
    assert_eq!(exec(srv, &sql, &[Uuid::parse_str(job).unwrap()]).await, 1);
}

/// Poll the run until `done` holds (the engine ticks every 2 s).
async fn wait_run(srv: &Server, wf: &str, run: &str, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..150 {
        let (s, v) = srv.get(&admin(), &path(wf, &format!("/runs/{run}"))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        if done(&v) {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("run {run} never reached the expected state");
}

fn task<'a>(run: &'a Value, key: &str) -> &'a Value {
    run["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["task_key"] == key)
        .unwrap()
}

fn job_of(run: &Value, key: &str) -> Option<String> {
    task(run, key)["job_id"].as_str().map(String::from)
}

fn state(run: &Value, key: &str) -> String {
    task(run, key)["state"].as_str().unwrap().to_string()
}

// covers("AC-WF-03")
#[tokio::test]
async fn crud_and_the_workflow_acl() {
    let srv = Server::start().await;
    let sfx = unique();
    let runner = ext(&format!("runner-{sfx}"));
    let wf = create(
        &srv,
        &admin(),
        definition(&format!("wf-{sfx}"), vec![sql_task("a", &[], None)]),
    )
    .await;
    assert_eq!(wf["caller_level"], "IS_OWNER");
    assert_eq!(wf["run_as"], ADMIN);
    let id = wf["id"].as_str().unwrap();
    assert!(listed(&srv, &admin(), id).await, "{id} is not listed");
    let (s, _) = srv.get(&runner, &path(id, "")).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no CAN_VIEW yet");
    let grant =
        json!({ "changes": [{ "principal": format!("runner-{sfx}"), "add": ["CAN_MANAGE_RUN"] }] });
    let (s, v) = srv.patch(&admin(), &path(id, "/permissions"), grant).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // CAN_MANAGE_RUN: read, run and cancel.
    let (s, got) = srv.get(&runner, &path(id, "")).await;
    assert_eq!(
        (s, got["caller_level"].as_str()),
        (StatusCode::OK, Some("CAN_MANAGE_RUN"))
    );
    let (s, run) = srv.post(&runner, &path(id, "/runs"), json!({})).await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    let run_id = run["run_id"].as_str().unwrap();
    let (s, v) = srv
        .post(
            &runner,
            &path(id, &format!("/runs/{run_id}/cancel")),
            json!({}),
        )
        .await;
    assert_eq!(
        (s, v["state"].as_str()),
        (StatusCode::OK, Some("cancelled")),
        "{v}"
    );
    runner_cannot_edit(&srv, id, &runner, &sfx).await;
    owner_edits_pauses_and_deletes(&srv, id, &sfx).await;
}

/// Whether `id` is on any page of listWorkflows (the dev stack keeps
/// every earlier run's workflows, so one page is not enough).
async fn listed(srv: &Server, token: &str, id: &str) -> bool {
    let mut url = format!("{WORKFLOWS}?max_results=200");
    loop {
        let (s, list) = srv.get(token, &url).await;
        assert_eq!(s, StatusCode::OK, "{list}");
        let found = list["workflows"]
            .as_array()
            .is_some_and(|ws| ws.iter().any(|w| w["id"] == id));
        match list["next_page_token"].as_str() {
            _ if found => return true,
            Some(next) if !next.is_empty() => {
                // URL-safe base64 (kernel paging): no escaping needed.
                url = format!("{WORKFLOWS}?max_results=200&page_token={next}");
            }
            _ => return false,
        }
    }
}

/// CAN_MANAGE_RUN does not edit the tasks, the schedule, the run-as or the ACL.
async fn runner_cannot_edit(srv: &Server, id: &str, runner: &str, sfx: &str) {
    let edit = definition(&format!("wf-{sfx}"), vec![sql_task("b", &[], None)]);
    let (s, _) = srv
        .call(runner, Method::PUT, &path(id, ""), Some(edit.clone()))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = srv
        .post(runner, &path(id, "/pause"), json!({ "paused": true }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = srv.get(runner, &path(id, "/permissions")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = srv.delete(runner, &path(id, "")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

/// The owner edits, changes run-as and pauses.
async fn owner_edits_pauses_and_deletes(srv: &Server, id: &str, sfx: &str) {
    let edit = definition(&format!("wf-{sfx}"), vec![sql_task("b", &[], None)]);
    let (s, v) = srv
        .call(&admin(), Method::PUT, &path(id, ""), Some(edit))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // IS_OWNER changes run_as; to another user it also needs WORKSPACE_ADMIN
    // (business-spec identity_objects rules), which the admin holds.
    let mut other = definition(&format!("wf-{sfx}"), vec![sql_task("b", &[], None)]);
    other["run_as"] = json!(format!("runner-{sfx}"));
    let (s, v) = srv
        .call(&admin(), Method::PUT, &path(id, ""), Some(other))
        .await;
    assert_eq!(
        (s, v["run_as"].as_str()),
        (StatusCode::OK, Some(format!("runner-{sfx}").as_str())),
        "{v}"
    );
    let (s, v) = srv
        .post(&admin(), &path(id, "/pause"), json!({ "paused": true }))
        .await;
    assert_eq!((s, v["paused"].as_bool()), (StatusCode::OK, Some(true)));
    let cycle = definition(
        "cycle",
        vec![sql_task("a", &["b"], None), sql_task("b", &["a"], None)],
    );
    let (s, v) = srv.post(&admin(), WORKFLOWS, cycle).await;
    assert_eq!(
        (s, v["error_code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("INVALID_PARAMETER_VALUE"))
    );
    let (s, _) = srv.delete(&admin(), &path(id, "")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = srv.get(&admin(), &path(id, "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

// covers("AC-WF-01")
#[tokio::test]
async fn a_three_task_run_end_to_end_and_its_repair() {
    let srv = Server::start().await;
    let sfx = unique();
    let (compute, holder) = held_compute(&srv, &sfx).await;
    let on = Some(compute.as_str());
    let mut c = sql_task("c", &["b"], on);
    c["max_retries"] = json!(0);
    let tasks = vec![sql_task("a", &[], on), sql_task("b", &["a"], on), c];
    let wf = create(&srv, &admin(), definition(&format!("chain-{sfx}"), tasks)).await;
    let id = wf["id"].as_str().unwrap().to_string();
    let (s, run) = srv
        .post(
            &admin(),
            &path(&id, "/runs"),
            json!({ "parameters": { "day": "2026-12-01" } }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    let run_id = run["run_id"].as_str().unwrap().to_string();
    let r = wait_run(&srv, &id, &run_id, |r| job_of(r, "a").is_some()).await;
    assert_eq!(
        (state(&r, "b"), state(&r, "c")),
        ("queued".into(), "queued".into())
    );
    let job_a = job_of(&r, "a").unwrap();
    let (s, job) = srv.get(&admin(), &format!("/1.0/lake/jobs/{job_a}")).await;
    assert_eq!(s, StatusCode::OK, "{job}");
    assert_eq!(job["run_as"], ADMIN);
    assert_eq!(
        job["payload"]["sql"],
        "SELECT 'a' AS task, DATE '2026-12-01' AS day"
    );
    finish(&srv, &job_a, "succeeded").await;
    let r = wait_run(&srv, &id, &run_id, |r| job_of(r, "b").is_some()).await;
    assert_eq!(state(&r, "a"), "succeeded");
    finish(&srv, &job_of(&r, "b").unwrap(), "succeeded").await;
    let r = wait_run(&srv, &id, &run_id, |r| job_of(r, "c").is_some()).await;
    finish(&srv, &job_of(&r, "c").unwrap(), "failed").await;
    let r = wait_run(&srv, &id, &run_id, |r| r["state"] == "failed").await;
    assert_eq!(
        (state(&r, "a"), state(&r, "b"), state(&r, "c")),
        ("succeeded".into(), "succeeded".into(), "failed".into())
    );
    repair_reruns_only_c(&srv, &id, &run_id).await;
    finish(&srv, &holder.to_string(), "cancelled").await;
    let (s, _) = srv
        .delete(&admin(), &format!("/1.0/lake/computes/{compute}"))
        .await;
    assert_eq!(
        s,
        StatusCode::NO_CONTENT,
        "the test's compute is removed again"
    );
}

/// Repair re-runs only the failed task c, as attempt 2 of the same run.
async fn repair_reruns_only_c(srv: &Server, id: &str, run_id: &str) {
    let (s, repaired) = srv
        .post(
            &admin(),
            &path(id, &format!("/runs/{run_id}/repair")),
            json!({}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{repaired}");
    assert_eq!(repaired["attempt"], 2);
    assert_eq!(
        (state(&repaired, "b"), state(&repaired, "c")),
        ("succeeded".into(), "queued".into())
    );
    let r = wait_run(srv, id, run_id, |r| job_of(r, "c").is_some()).await;
    finish(srv, &job_of(&r, "c").unwrap(), "succeeded").await;
    let r = wait_run(srv, id, run_id, |r| r["state"] == "succeeded").await;
    assert_eq!(r["parameters"]["day"], "2026-12-01");
    // Every job the run produced keeps its link (migration 0022): a, b, the
    // failed c and the repaired c, as system.lakeflow.job_runs exports them.
    let run = Uuid::parse_str(run_id).unwrap();
    let linked = "SELECT j.id FROM jobs j JOIN workflow_task_jobs t ON t.job_id = j.id \
                  WHERE t.run_id = $1";
    assert_eq!(exec(srv, linked, &[run]).await, 4, "jobs linked to the run");
    let c_jobs = "SELECT job_id FROM workflow_task_jobs WHERE run_id = $1 AND task_key = 'c'";
    assert_eq!(exec(srv, c_jobs, &[run]).await, 2, "both of c's jobs");
    let (s, runs) = srv.get(&admin(), &path(id, "/runs?state=succeeded")).await;
    assert_eq!(
        (s, runs["runs"].as_array().map(Vec::len)),
        (StatusCode::OK, Some(1))
    );
}
