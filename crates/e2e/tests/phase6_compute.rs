//! Phase-6 exit criteria (architecture rollout.phase_6): AC-COMP-01..05 and
//! AC-INS-02 in saas, hybrid and byoc, serverless in saas and byoc only.
//!
//! Per mode, against real processes (a metastore, the mode's agent and a
//! byoc deployment):
//! - lifecycle: a sized job pool starts on its first job, runs at most
//!   max_workers jobs at once with the size's threads and memory limit,
//!   refuses a member without CAN_USE, shows its agent's heartbeat in
//!   health, stops after auto_stop_minutes idle and starts on the next job.
//! - limits: past the compute policy is INVALID_PARAMETER_VALUE, past the
//!   worker quota RESOURCE_EXHAUSTED; serverless runs a job in saas and byoc
//!   and is refused for a hybrid account.
//!
//! The engine gate (AC-COMP-04/05) is in phase6_engines.rs.

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::lake::{COMPUTES, compute_path, expect};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::byoc::{PULL_WAIT, deployment};
use lake_e2e::harness::phase5::{JOB_WAIT, text};
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::tenancy::ensure_error;
use lake_e2e::harness::{Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const OWNER: &str = "e2e_comp_owner";
const STRANGER: &str = "e2e_comp_stranger";
/// auto_stop_minutes (1) plus the scheduler's ticks and a slow machine.
const STOP_WAIT: Duration = Duration::from_secs(150);

fn options(quotas: Option<Value>) -> SiteOptions {
    SiteOptions {
        quotas,
        members: vec![OWNER.into(), STRANGER.into()],
        ..SiteOptions::default()
    }
}

fn name(prefix: &str) -> String {
    unique(prefix).replace('_', "-")
}

async fn create(api: &Api, body: Value) -> Result<Value> {
    expect("createCompute", api.create_compute(body).await?, 201)
}

async fn submit(api: &Api, catalog: &str, sql: &str, compute: &str) -> Result<String> {
    let job = expect(
        "submitJob",
        api.submit_sql_on(catalog, sql, Some(compute)).await?,
        202,
    )?;
    Ok(text(&job, "id")?.to_string())
}

async fn done_ok(api: &Api, id: &str) -> Result<Value> {
    let job = api.wait_job_done(id, JOB_WAIT).await?;
    ensure!(job["status"] == json!("succeeded"), "{job}");
    Ok(job)
}

/// Polls the compute while two jobs are outstanding: never more than one
/// running (max_workers 1); true when the second was seen waiting.
async fn watch_admission(api: &Api, compute: &str, jobs: &[String]) -> Result<bool> {
    let mut saw_queue = false;
    let deadline = Instant::now() + JOB_WAIT;
    loop {
        let c = api.compute(compute).await?;
        let running = c["running_jobs"].as_i64().unwrap_or(0);
        ensure!(running <= 1, "max_workers 1 but {running} running: {c}");
        saw_queue |= running == 1 && c["queued_jobs"].as_i64().unwrap_or(0) >= 1;
        let mut all_done = true;
        for id in jobs {
            let j = api.get_job(id).await?;
            all_done &= matches!(
                j["status"].as_str(),
                Some("succeeded" | "failed" | "cancelled")
            );
        }
        if all_done {
            return Ok(saw_queue);
        }
        ensure!(Instant::now() < deadline, "jobs never finished: {c}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// AC-INS-02: the compute's health shows its state and the plane's agent
/// heartbeating within one interval (lease / 3 = 2 s, plus slack).
async fn check_health(site: &Site, api: &Api, compute: &str) -> Result<()> {
    let h = expect(
        "getComputeHealth",
        api.get(&compute_path(compute, "/health")).await?,
        200,
    )?;
    ensure!(h["state"].is_string(), "{h}");
    ensure!(!h["timeline"].as_array().is_none_or(Vec::is_empty), "{h}");
    let agents = h["agents"].as_array().cloned().unwrap_or_default();
    let mine = agents
        .iter()
        .find(|a| a["id"] == json!(site.agent_id))
        .with_context(|| format!("agent {} not in health: {h}", site.agent_id))?;
    ensure!(mine["connected"] == json!(true), "{h}");
    let beat = mine["last_heartbeat_at"].as_i64().context("heartbeat")?;
    let age = chrono::Utc::now().timestamp_millis() - beat;
    ensure!(age < 10_000, "last heartbeat {age} ms ago: {h}");
    Ok(())
}

async fn lifecycle(site: &Site) -> Result<()> {
    let sb = site.sandbox(OWNER, &[]).await?;
    let owner = site.user(OWNER);
    let pool = create(
        &owner,
        json!({ "name": name("pool"), "engine": "duckdb", "kind": "job_pool",
                "size": "2X-Small", "max_workers": 1, "auto_stop_minutes": 1 }),
    )
    .await?;
    let id = text(&pool, "id")?.to_string();
    ensure!(pool["state"] == json!("stopped"), "{pool}");
    ensure!(pool["caller_level"] == json!("IS_OWNER"), "{pool}");

    let refused = site
        .user(STRANGER)
        .submit_sql_on(&sb.catalog, "SELECT 1", Some(&id))
        .await?;
    ensure_error("job without CAN_USE", &refused, 403, "PERMISSION_DENIED")?;

    sizing_and_admission(site, &sb, &id).await?;
    check_health(site, &owner, &id).await?;
    stop_and_restart(&owner, &sb, &id).await
}

/// 2X-Small: 2 threads, 4 GB (DuckDB shows 3.7 GiB); max_workers 1 makes
/// the second job wait.
async fn sizing_and_admission(site: &Site, sb: &Sandbox, id: &str) -> Result<()> {
    let owner = site.user(OWNER);
    let sized = "SELECT 1 AS ok WHERE current_setting('threads') = 2 \
                 AND current_setting('memory_limit') LIKE '3.7%'";
    let heavy = "SELECT count(*) AS n FROM range(3000000000)";
    let first = submit(&owner, &sb.catalog, heavy, id).await?;
    let started = owner.compute(id).await?;
    ensure!(
        started["state"] != json!("stopped"),
        "a job starts it: {started}"
    );
    let second = submit(&owner, &sb.catalog, sized, id).await?;
    let saw_queue = watch_admission(&owner, id, &[first.clone(), second.clone()]).await?;
    ensure!(saw_queue, "the second job never waited for the first");
    done_ok(&owner, &first).await?;
    let job = done_ok(&owner, &second).await?;
    ensure!(
        job["result"]["row_counts"] == json!([1]),
        "size limits: {job}"
    );
    ensure!(job["claimed_by"] == json!(site.agent_id), "{job}");
    Ok(())
}

/// Auto-stop after one idle minute, start on the next job.
async fn stop_and_restart(owner: &Api, sb: &Sandbox, id: &str) -> Result<()> {
    owner
        .wait_compute(id, STOP_WAIT, |c| c["state"] == json!("stopped"))
        .await
        .context("auto-stop after 1 idle minute")?;
    let again = submit(owner, &sb.catalog, "SELECT 1", id).await?;
    let restarted = owner.compute(id).await?;
    ensure!(restarted["state"] != json!("stopped"), "{restarted}");
    done_ok(owner, &again).await?;
    // The byoc account is shared by the binary: free its workers.
    owner.post(&compute_path(id, "/stop"), json!({})).await?;
    owner
        .wait_compute(id, STOP_WAIT, |c| c["state"] == json!("stopped"))
        .await?;
    Ok(())
}

// covers("AC-COMP-01")
// covers("AC-INS-02")
#[tokio::test]
async fn a_compute_sizes_admits_stops_and_restarts_in_saas() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let site = Site::open(&stack, SiteMode::Saas, options(None))
        .await
        .unwrap();
    lifecycle(&site).await.unwrap();
}

// covers("AC-COMP-01")
// covers("AC-INS-02")
#[tokio::test]
async fn a_compute_sizes_admits_stops_and_restarts_in_hybrid() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let site = Site::open(&stack, SiteMode::Hybrid, options(None))
        .await
        .unwrap();
    lifecycle(&site).await.unwrap();
}

// covers("AC-COMP-01")
// covers("AC-INS-02")
#[tokio::test]
async fn a_compute_sizes_admits_stops_and_restarts_in_byoc() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let site = Site::open(&stack, SiteMode::Byoc, options(None))
        .await
        .unwrap();
    lifecycle(&site).await.unwrap();
}

/// The quota as the account's own metastore enforces it (byoc: after a pull).
async fn wait_quota(site: &Site, workers: i64) -> Result<()> {
    let deadline = Instant::now() + PULL_WAIT;
    loop {
        let summary = site.tenant.admin().account_summary().await?;
        if summary["quotas"]["max_running_workers"] == json!(workers) {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "quota never reached the deployment: {summary}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Stops every running compute of the account (byoc: earlier tests of the
/// binary share it), so the quota counts only this test's workers.
async fn stop_all(site: &Site) -> Result<()> {
    let admin = site.admin();
    let list = admin.get_ok(COMPUTES).await?;
    for c in list["computes"].as_array().cloned().unwrap_or_default() {
        if c["state"] == json!("stopped") {
            continue;
        }
        let id = text(&c, "id")?;
        admin.post(&compute_path(id, "/stop"), json!({})).await?;
        admin
            .wait_compute(id, STOP_WAIT, |c| c["state"] == json!("stopped"))
            .await?;
    }
    Ok(())
}

async fn limits(site: &Site) -> Result<()> {
    stop_all(site).await?;
    let owner = site.user(OWNER);
    let policy = owner
        .create_compute(json!({ "name": name("big"), "engine": "duckdb",
                                "kind": "job_pool", "max_workers": 99 }))
        .await?;
    ensure_error("past the policy", &policy, 400, "INVALID_PARAMETER_VALUE")?;

    let two = |n: &str| json!({ "name": name(n), "engine": "duckdb", "kind": "job_pool", "max_workers": 2 });
    let a = create(&owner, two("qa")).await?;
    let b = create(&owner, two("qb")).await?;
    let (a, b) = (text(&a, "id")?.to_string(), text(&b, "id")?.to_string());
    expect(
        "start a",
        owner.post(&compute_path(&a, "/start"), json!({})).await?,
        200,
    )?;
    let past = owner.post(&compute_path(&b, "/start"), json!({})).await?;
    ensure_error("past the worker quota", &past, 429, "RESOURCE_EXHAUSTED")?;
    expect(
        "stop a",
        owner.post(&compute_path(&a, "/stop"), json!({})).await?,
        200,
    )?;
    owner
        .wait_compute(&a, STOP_WAIT, |c| c["state"] == json!("stopped"))
        .await?;

    let serverless = json!({ "name": name("sl"), "engine": "duckdb", "kind": "job_pool",
                             "placement": "serverless", "max_workers": 1 });
    if site.mode == SiteMode::Hybrid {
        let refused = owner.create_compute(serverless).await?;
        ensure_error(
            "serverless in hybrid",
            &refused,
            400,
            "INVALID_PARAMETER_VALUE",
        )?;
        return Ok(());
    }
    let sl = create(&owner, serverless).await?;
    ensure!(sl["placement"] == json!("serverless"), "{sl}");
    let sb = site.sandbox(OWNER, &[]).await?;
    let sl = text(&sl, "id")?;
    let job = submit(&owner, &sb.catalog, "SELECT 1", sl).await?;
    done_ok(&owner, &job).await?;
    owner.post(&compute_path(sl, "/stop"), json!({})).await?;
    Ok(())
}

const QUOTA: i64 = 3;

// covers("AC-COMP-02")
#[tokio::test]
async fn policies_quotas_and_serverless_hold_in_saas() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let quotas = json!({ "max_running_workers": QUOTA });
    let site = Site::open(&stack, SiteMode::Saas, options(Some(quotas)))
        .await
        .unwrap();
    limits(&site).await.unwrap();
}

// covers("AC-COMP-02")
#[tokio::test]
async fn policies_quotas_and_serverless_hold_in_hybrid() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let quotas = json!({ "max_running_workers": QUOTA });
    let site = Site::open(&stack, SiteMode::Hybrid, options(Some(quotas)))
        .await
        .unwrap();
    limits(&site).await.unwrap();
}

// covers("AC-COMP-02")
#[tokio::test]
async fn policies_quotas_and_serverless_hold_in_byoc() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let d = deployment().unwrap();
    let before = stack.platform().get_account(&d.account.id).await.unwrap();
    let restore = before["quotas"]["max_running_workers"].clone();
    let quota = json!({ "quotas": { "max_running_workers": QUOTA } });
    stack
        .platform()
        .update_account_ok(&d.account.id, quota)
        .await
        .unwrap();
    let site = Site::open(&stack, SiteMode::Byoc, options(None))
        .await
        .unwrap();
    wait_quota(&site, QUOTA).await.unwrap();
    let result = limits(&site).await;
    let back = json!({ "quotas": { "max_running_workers": restore } });
    stack
        .platform()
        .update_account_ok(&d.account.id, back)
        .await
        .unwrap();
    result.unwrap();
}
