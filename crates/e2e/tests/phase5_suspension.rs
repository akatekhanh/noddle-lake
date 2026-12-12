//! Phase-5 exit criterion AC-TEN-03 (business-spec tenancy.rules): a
//! platform admin suspends an account; every call of its principals - any
//! operation of the contract, as account admin, workspace member or job -
//! is PERMISSION_DENIED and its pending job is not offered to a connected,
//! working agent. After reactivation the same calls succeed, the job runs,
//! and the account's data is as it was.

use anyhow::{Result, ensure};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::contract_ops::{Operation, not_answering, operations};
use lake_e2e::harness::metastore::LEASE_SECS;
use lake_e2e::harness::phase5::{run_sql_ok, text};
use lake_e2e::harness::tenancy::{Tenant, ensure_error, field_values, workspace_name};
use lake_e2e::harness::{AgentProcess, Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::Duration;

const OWNER: &str = "e2e_susp_owner";

struct Scene {
    tenant: Tenant,
    ws_name: String,
    ws_id: String,
    sb: Sandbox,
    table: String,
    group: String,
}

/// A workspace, a table with two rows (written by a DuckDB worker, no
/// agent needed) and a group.
async fn scene(stack: &Stack) -> Result<Scene> {
    let tenant = stack.create_account("saas", None).await?;
    let ws_name = workspace_name("e2esusp");
    let ws_id = tenant.workspace(&ws_name, None, &[OWNER]).await?;
    let sb = tenant.sandbox(OWNER, &[]).await?;
    let table = format!("lake.{}.{}", sb.schema, unique("t"));
    let out = tenant
        .worker(&sb.catalog, OWNER)?
        .sql(&format!("CREATE TABLE {table} (id INTEGER)"))
        .sql(&format!("INSERT INTO {table} VALUES (1), (2)"))
        .run()?;
    ensure!(out.ok, "{}", out.stderr);
    let group = unique("e2e_susp_group");
    tenant.admin().create_group(&group, &[OWNER]).await?;
    Ok(Scene {
        tenant,
        ws_name,
        ws_id,
        sb,
        table,
        group,
    })
}

fn callers(s: &Scene) -> Vec<Api> {
    vec![
        s.tenant.admin(),
        s.tenant.user_in(OWNER, &s.ws_name),
        s.tenant.job(OWNER),
    ]
}

fn account_ops() -> Vec<Operation> {
    let ops = operations().unwrap_or_default();
    ops.into_iter()
        .filter(|o| !o.is_platform() && o.platform_token)
        .collect()
}

/// Calls with real names and ids; (what, status) once suspended or not.
async fn real_calls(s: &Scene) -> Result<Vec<(String, u16)>> {
    let api = s.tenant.user_in(OWNER, &s.ws_name);
    let admin = s.tenant.admin();
    let mut seen = Vec::new();
    let catalog = format!("/2.1/unity-catalog/catalogs/{}", s.sb.catalog);
    let workspace = format!("/1.0/lake/workspaces/{}", s.ws_id);
    for (who, path) in [
        (&api, catalog.as_str()),
        (&api, workspace.as_str()),
        (&admin, "/1.0/lake/account"),
        (&admin, "/1.0/lake/account/workspaces"),
        (&admin, "/1.0/lake/system-tables"),
    ] {
        let (status, _) = who.call("GET", path, None, &[]).await?;
        seen.push((path.to_string(), status));
    }
    Ok(seen)
}

/// The table's rows as the owner's DuckDB worker reads them.
fn rows(s: &Scene) -> Result<Vec<Value>> {
    let out = s
        .tenant
        .worker(&s.sb.catalog, OWNER)?
        .sql(&format!("SELECT id FROM {} ORDER BY id", s.table))
        .run()?;
    ensure!(out.ok, "{}", out.stderr);
    Ok(out.rows(0).into_iter().cloned().collect())
}

async fn suspend(stack: &Stack, s: &Scene) -> Result<()> {
    let platform = stack.platform();
    let body = json!({ "status": "suspended" });
    let got = platform.update_account_ok(&s.tenant.id, body).await?;
    ensure!(got["status"] == json!("suspended"), "{got}");
    ensure!(got["suspended_at"].as_i64().unwrap_or(0) > 0, "{got}");
    let listed = platform.all_accounts(Some("suspended")).await?;
    ensure!(
        field_values(&listed, "id").contains(&s.tenant.id),
        "listAccounts"
    );
    Ok(())
}

async fn check_refused(s: &Scene) -> Result<()> {
    let ops = account_ops();
    for api in callers(s) {
        let wrong = not_answering(&api, &ops, 403).await?;
        ensure!(
            wrong.is_empty(),
            "{} while suspended: {wrong:#?}",
            api.token
        );
    }
    for (path, status) in real_calls(s).await? {
        ensure!(status == 403, "{path}: HTTP {status} while suspended");
    }
    let reply = s
        .tenant
        .admin()
        .call("GET", "/1.0/lake/account", None, &[])
        .await?;
    ensure_error("getAccountSummary", &reply, 403, "PERMISSION_DENIED")?;
    ensure!(
        rows(s).is_err(),
        "a worker read the table of a suspended account"
    );
    Ok(())
}

/// The bootstrap account's job runs: agent-1 is connected and working.
async fn agent_is_working(stack: &Stack) -> Result<()> {
    let user = unique("e2e_susp_other");
    let sb = stack.sandbox(&user, &[]).await?;
    run_sql_ok(&stack.user(&user), &sb.catalog, "SELECT 1 AS one").await?;
    Ok(())
}

// covers("AC-TEN-03")
#[tokio::test]
async fn a_suspended_account_is_refused_everything_and_reactivation_restores_it() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let s = scene(&stack).await.unwrap();
    let before_rows = rows(&s).unwrap();
    let owner = s.tenant.user_in(OWNER, &s.ws_name);
    let job = owner
        .submit_sql_job(
            &s.sb.catalog,
            &format!("SELECT count(*) AS n FROM {}", s.table),
            1,
        )
        .await
        .unwrap();
    let job_id = text(&job, "id").unwrap().to_string();

    suspend(&stack, &s).await.unwrap();
    check_refused(&s).await.unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    agent_is_working(&stack).await.unwrap();
    tokio::time::sleep(Duration::from_secs(LEASE_SECS * 2)).await;

    let platform = stack.platform();
    let body = json!({ "status": "active" });
    let got = platform
        .update_account_ok(&s.tenant.id, body)
        .await
        .unwrap();
    assert_eq!(got["status"], json!("active"), "{got}");
    assert!(got["suspended_at"].is_null(), "{got}");
    // Not claimed while suspended: the first attempt runs only now.
    let done = owner
        .wait_job_done(&job_id, Duration::from_secs(180))
        .await
        .unwrap();
    assert_eq!(done["status"], json!("succeeded"), "{done}");
    assert_eq!(done["attempt"], json!(1), "{done}");
    assert_eq!(done["claimed_by"], json!("agent-1"), "{done}");
    assert_eq!(done["result"]["row_counts"], json!([1]), "{done}");
    assert!(
        done["created_at"].as_i64() < done["finished_at"].as_i64(),
        "{done}"
    );

    for (path, status) in real_calls(&s).await.unwrap() {
        assert_eq!(status, 200, "{path} after reactivation");
    }
    assert_eq!(rows(&s).unwrap(), before_rows, "data unchanged");
    let groups = s
        .tenant
        .admin()
        .get_ok("/2.0/preview/scim/v2/Groups")
        .await
        .unwrap();
    let names = field_values(groups["Resources"].as_array().unwrap(), "displayName");
    assert!(names.contains(&s.group), "{groups}");
}

// covers("AC-TEN-03")
#[tokio::test]
async fn suspension_is_per_account_and_only_platform_admins_change_it() {
    let stack = Stack::up().unwrap();
    let s = scene(&stack).await.unwrap();
    let other = stack.create_account("saas", None).await.unwrap();
    suspend(&stack, &s).await.unwrap();
    let summary = other.admin().account_summary().await.unwrap();
    assert_eq!(summary["status"], json!("active"), "{summary}");
    let (status, v) = stack
        .account_admin()
        .call("GET", "/2.1/unity-catalog/catalogs", None, &[])
        .await
        .unwrap();
    assert_eq!(status, 200, "the bootstrap account: {v}");
    // Its own admin cannot lift it (the platform API refuses account tokens).
    let path = format!("/1.0/platform/accounts/{}", s.tenant.id);
    let body = json!({ "status": "active" });
    let reply = s
        .tenant
        .admin()
        .call("PATCH", &path, Some(body), &[])
        .await
        .unwrap();
    ensure_error("updateAccount", &reply, 401, "UNAUTHENTICATED").unwrap();
    let got = stack.platform().get_account(&s.tenant.id).await.unwrap();
    assert_eq!(got["status"], json!("suspended"), "{got}");
}
