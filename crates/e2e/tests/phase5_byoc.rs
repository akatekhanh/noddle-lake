//! Phase-5 exit criterion AC-TEN-06 (business-spec tenancy.modes byoc): a
//! dedicated deployment (harness::byoc - its own metastore, database, agent
//! stream and agent) serves exactly the byoc account it was made for, pulls
//! that account's record, status and quotas from the platform (the e2e
//! metastore) and pushes health and usage only. A quota or a suspension
//! set on the platform applies after the next pull, and the platform never
//! opens a connection to the deployment.
//!
//! All tests share the binary's one deployment and account, so each runs
//! alone (`exclusive`) and leaves the account active with roomy quotas.

use anyhow::{Context, Result, bail, ensure};
use lake_e2e::clients::metastore::Api;
use lake_e2e::clients::platform::{ACCOUNTS, deployment_record, deployment_reports, report_body};
use lake_e2e::harness::byoc::{Deployment, PULL_WAIT, deployment, ports};
use lake_e2e::harness::metastore;
use lake_e2e::harness::phase5::run_sql_ok;
use lake_e2e::harness::sockets::{Sampler, connections_to};
use lake_e2e::harness::tenancy::{FIRST_ADMIN, ensure_error, workspace_name};
use lake_e2e::harness::{Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const OWNER: &str = "e2e_byoc_owner";
const ROOMY: u64 = 1000;

/// Sets quotas on the platform and waits until the deployment shows them.
async fn platform_quotas(stack: &Stack, d: &Deployment, quotas: Value) -> Result<()> {
    let body = json!({ "quotas": quotas });
    stack
        .platform()
        .update_account_ok(&d.account.id, body)
        .await?;
    let admin = d.tenant.admin();
    let deadline = Instant::now() + PULL_WAIT;
    loop {
        let summary = admin.account_summary().await?;
        let obj = quotas.as_object().context("quotas")?;
        if obj.iter().all(|(k, v)| summary["quotas"][k] == *v) {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("the deployment never pulled {quotas}: {summary}");
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn roomy(stack: &Stack, d: &Deployment) -> Result<()> {
    let q = json!({ "max_workspaces": ROOMY, "workspace_creations_per_day": ROOMY });
    platform_quotas(stack, d, q).await
}

/// Sets the status on the platform; waits until a deployment call answers `status`.
async fn platform_status(stack: &Stack, d: &Deployment, value: &str, status: u16) -> Result<()> {
    let body = json!({ "status": value });
    stack
        .platform()
        .update_account_ok(&d.account.id, body)
        .await?;
    let admin = d.tenant.admin();
    let deadline = Instant::now() + PULL_WAIT;
    loop {
        let (s, v) = admin.call("GET", "/1.0/lake/account", None, &[]).await?;
        if s == status {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("after {value} on the platform the deployment still answers {s} {v}");
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn deployment_api(d: &Deployment, token: &str) -> Api {
    Api::new(&d.account.base, &format!("deployment:{token}"))
}

// covers("AC-TEN-06")
#[tokio::test]
async fn the_deployment_serves_only_its_own_account() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let d = deployment().unwrap();
    let summary = d.tenant.admin().account_summary().await.unwrap();
    assert_eq!(summary["id"], json!(d.account.id), "{summary}");
    assert_eq!(summary["name"], json!(d.account.name), "{summary}");
    assert_eq!(summary["deployment_mode"], json!("byoc"), "{summary}");

    // Another account's principals are unknown here.
    let other = stack.create_account("saas", None).await.unwrap();
    for api in [
        other.on(&d.base).admin(),
        other.on(&d.base).job(FIRST_ADMIN),
    ] {
        for path in [
            "/1.0/lake/account",
            "/2.1/unity-catalog/catalogs",
            "/1.0/lake/me",
        ] {
            let reply = api.call("GET", path, None, &[]).await.unwrap();
            ensure_error(
                &format!("{} {path}", api.token),
                &reply,
                401,
                "UNAUTHENTICATED",
            )
            .unwrap();
        }
    }
    // No platform API on a deployment.
    let platform_here = Api::new(&d.base, &stack.platform().token);
    for path in [ACCOUNTS.to_string(), format!("{ACCOUNTS}/{}", d.account.id)] {
        let (s, v) = platform_here.call("GET", &path, None, &[]).await.unwrap();
        assert!(s == 401 || s == 404, "{path} on the deployment: {s} {v}");
    }
    // The deployment's catalogs are not on the platform, and the reverse.
    let catalog = unique("e2e_byoc_only");
    d.tenant.admin().create_catalog(&catalog).await.unwrap();
    let (s, v) = d.account.admin().get_catalog(&catalog).await.unwrap();
    assert!(
        s == 401 || s == 403 || s == 404,
        "the platform serves byoc data: {s} {v}"
    );
}

// covers("AC-TEN-06")
#[tokio::test]
async fn deployment_operations_accept_only_that_deployments_token() {
    let stack = Stack::up().unwrap();
    let d = deployment().unwrap();
    let token = d.token().unwrap();
    let mine = deployment_api(d, &token);
    let record = mine
        .get_ok(&deployment_record(&d.account.id))
        .await
        .unwrap();
    assert_eq!(record["id"], json!(d.account.id), "{record}");
    assert_eq!(record["deployment_mode"], json!("byoc"), "{record}");
    assert!(record["quotas"].is_object(), "{record}");

    let other = stack.create_account("saas", None).await.unwrap();
    let refusals = [
        (deployment_api(d, &token), deployment_record(&other.id)),
        (
            deployment_api(d, "e2e-not-a-token"),
            deployment_record(&d.account.id),
        ),
        (stack.platform(), deployment_record(&d.account.id)),
        (d.account.admin(), deployment_record(&d.account.id)),
    ];
    for (api, path) in refusals {
        let reply = api.call("GET", &path, None, &[]).await.unwrap();
        ensure_error(
            &format!("{} {path}", api.token),
            &reply,
            401,
            "UNAUTHENTICATED",
        )
        .unwrap();
    }
    let body = report_body("e2e", 1);
    let bad = deployment_api(d, "e2e-not-a-token");
    let path = deployment_reports(&d.account.id);
    let reply = bad
        .call("POST", &path, Some(body.clone()), &[])
        .await
        .unwrap();
    ensure_error(
        "a report with a wrong token",
        &reply,
        401,
        "UNAUTHENTICATED",
    )
    .unwrap();
    let reply = mine
        .call("POST", &deployment_reports(&other.id), Some(body), &[])
        .await;
    ensure_error(
        "a report for another account",
        &reply.unwrap(),
        401,
        "UNAUTHENTICATED",
    )
    .unwrap();
}

// covers("AC-TEN-06")
#[tokio::test]
async fn a_quota_set_on_the_platform_is_enforced_after_the_next_pull() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let d = deployment().unwrap();
    roomy(&stack, d).await.unwrap();
    let admin = d.tenant.admin();
    let now = admin.account_summary().await.unwrap()["usage"]["workspaces"]
        .as_i64()
        .unwrap();
    platform_quotas(&stack, d, json!({ "max_workspaces": now + 1 }))
        .await
        .unwrap();
    d.tenant
        .workspace(&workspace_name("e2ebyocq"), None, &[])
        .await
        .unwrap();
    let name = workspace_name("e2ebyocq_no");
    let reply = admin
        .try_create_workspace(json!({ "name": name }))
        .await
        .unwrap();
    ensure_error("past max_workspaces", &reply, 429, "RESOURCE_EXHAUSTED").unwrap();
    let all = admin.account_workspaces().await.unwrap();
    assert!(!all.iter().any(|w| w["name"] == json!(name)), "{all:?}");

    platform_quotas(&stack, d, json!({ "max_workspaces": now + 2 }))
        .await
        .unwrap();
    d.tenant
        .workspace(&workspace_name("e2ebyocq"), None, &[])
        .await
        .unwrap();
    roomy(&stack, d).await.unwrap();
}

/// The platform's process never connects to the deployment's ports; the
/// deployment connects to the platform (its pulls and reports).
fn check_direction(platform_seen: &[String], deployment_seen: &[String]) -> Result<()> {
    ensure!(
        !platform_seen.is_empty(),
        "the platform's sockets were never sampled"
    );
    let (http, agent, _) = ports(&lake_e2e::harness::Env::load());
    for port in [http, agent] {
        let hits = connections_to(platform_seen, port);
        ensure!(
            hits.is_empty(),
            "the platform connected to the deployment: {hits:?}"
        );
    }
    let platform_url = metastore::url()?;
    let platform_port: u16 = platform_url
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .parse()?;
    let pulls = connections_to(deployment_seen, platform_port);
    ensure!(
        !pulls.is_empty(),
        "the deployment never reached the platform"
    );
    Ok(())
}

// covers("AC-TEN-06")
#[tokio::test]
async fn a_suspension_on_the_platform_refuses_the_deployment_after_the_next_pull() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let d = deployment().unwrap();
    let platform_watch = Sampler::start(metastore::pid().unwrap());
    let deployment_watch = Sampler::start(d.pid);

    platform_status(&stack, d, "suspended", 403).await.unwrap();
    let admin = d.tenant.admin();
    for (method, path) in [
        ("GET", "/2.1/unity-catalog/catalogs"),
        ("GET", "/1.0/lake/jobs"),
    ] {
        let reply = admin.call(method, path, None, &[]).await.unwrap();
        ensure_error(path, &reply, 403, "PERMISSION_DENIED").unwrap();
    }
    let body = json!({ "name": workspace_name("e2ebyocs") });
    let reply = admin.try_create_workspace(body).await.unwrap();
    ensure_error("createWorkspace", &reply, 403, "PERMISSION_DENIED").unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;

    platform_status(&stack, d, "active", 200).await.unwrap();
    let (s, v) = admin
        .call("GET", "/2.1/unity-catalog/catalogs", None, &[])
        .await
        .unwrap();
    assert_eq!(s, 200, "{v}");
    check_direction(&platform_watch.finish(), &deployment_watch.finish()).unwrap();
}

// covers("AC-TEN-06")
#[tokio::test]
async fn health_and_usage_reports_show_on_the_platform_without_names() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let d = deployment().unwrap();
    roomy(&stack, d).await.unwrap();
    let started = lake_e2e::harness::audit::now_ms();
    let _agent = d.agent().unwrap();
    let ws = workspace_name("e2ebyocr");
    d.tenant.workspace(&ws, None, &[OWNER]).await.unwrap();
    let sb = d.tenant.sandbox(OWNER, &[]).await.unwrap();
    let job = run_sql_ok(
        &d.tenant.user_in(OWNER, &ws),
        &sb.catalog,
        "SELECT 1 AS one",
    )
    .await
    .unwrap();
    assert_eq!(job["claimed_by"], json!(d.agent_id), "{job}");

    let count = d.tenant.admin().account_summary().await.unwrap()["usage"]["workspaces"].clone();
    let platform = stack.platform();
    let deadline = Instant::now() + PULL_WAIT;
    let seen = loop {
        let got = platform.get_account(&d.account.id).await.unwrap();
        let reported = got["deployment"]["last_seen_at"].as_i64().unwrap_or(0) > started
            && got["deployment"]["version"].is_string()
            && got["workspace_count"] == count;
        if reported {
            break got;
        }
        assert!(
            Instant::now() < deadline,
            "no report reached the platform: {got}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let text = seen.to_string();
    for name in [ws.as_str(), sb.catalog.as_str(), OWNER] {
        assert!(!text.contains(name), "the platform got {name}: {seen}");
    }
    assert_eq!(seen["deployment_mode"], json!("byoc"), "{seen}");
}
