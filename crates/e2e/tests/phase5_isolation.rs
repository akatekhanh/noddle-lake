//! Phase-5 exit criterion AC-TEN-01 (business-spec tenancy.rules): two saas
//! accounts side by side, each with a workspace, catalog, table, job, group,
//! mart and database instance made by a principal of the same name. Every
//! read or write of one account's object by the other's principals - by id
//! or by name, as engine, job or account admin - is NOT_FOUND or
//! PERMISSION_DENIED, lists never show it, audit events stay in their
//! account, and a token naming account A with a workspace of B is
//! UNAUTHENTICATED. The bootstrap account (old token shapes) sees neither.
//!
//! One managed agent (agent-1) runs both accounts' jobs.

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::audit::{ACCOUNT_EVENTS, workspace_events};
use lake_e2e::clients::gateway::query;
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::audit::{ids, now_ms};
use lake_e2e::harness::phase5::{run_sql_ok, text};
use lake_e2e::harness::tenancy::workspace_name;
use lake_e2e::harness::tenancy::{Tenant, ensure_error, ensure_hidden, field_values};
use lake_e2e::harness::{AgentProcess, Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::Duration;

/// The same principal name in both accounts: two principals.
const OWNER: &str = "e2e_iso_owner";
const WAIT: Duration = Duration::from_secs(180);

/// One account's objects.
struct Side {
    tenant: Tenant,
    ws_name: String,
    ws_id: String,
    sb: Sandbox,
    table: String,
    table_id: String,
    job_id: String,
    group_id: String,
    group_name: String,
    mart_id: String,
    mart_db: String,
    mart_table: String,
    instance: String,
}

async fn wait_ok(api: &Api, id: &Value) -> Result<Value> {
    let id = id.as_str().context("job id")?;
    let job = api.wait_job_done(id, WAIT).await?;
    ensure!(job["status"] == json!("succeeded"), "{job}");
    Ok(job)
}

/// A table written by jobs; returns (full name, table id, last job id).
async fn table(tenant: &Tenant, sb: &Sandbox) -> Result<(String, String, String)> {
    let api = tenant.user(OWNER);
    let name = unique("t");
    let lake = format!("lake.{}.{name}", sb.schema);
    run_sql_ok(
        &api,
        &sb.catalog,
        &format!("CREATE TABLE {lake} (id INTEGER)"),
    )
    .await?;
    let insert = format!("INSERT INTO {lake} VALUES (1), (2)");
    let job = run_sql_ok(&api, &sb.catalog, &insert).await?;
    let full = format!("{}.{}.{name}", sb.catalog, sb.schema);
    let (s, t) = api.get_table(&full).await?;
    ensure!(s == 200, "{t}");
    Ok((full, text(&t, "table_id")?.into(), text(&job, "id")?.into()))
}

async fn side(tenant: Tenant) -> Result<Side> {
    let ws_name = workspace_name("e2eiso");
    let ws_id = tenant.workspace(&ws_name, None, &[OWNER]).await?;
    let sb = tenant.sandbox(OWNER, &[]).await?;
    let (table, table_id, job_id) = table(&tenant, &sb).await?;
    let group_name = unique("e2e_iso_group");
    let group = tenant.admin().create_group(&group_name, &[OWNER]).await?;
    let api = tenant.user(OWNER);
    let mart = api.create_mart(&unique("mart"), &table).await?;
    wait_ok(&api, &mart["last_job_id"]).await?;
    let instance = unique("db");
    let created = api.create_instance(&instance).await?;
    wait_ok(&api, &created["last_job_id"]).await?;
    Ok(Side {
        ws_name,
        ws_id,
        sb,
        table,
        table_id,
        job_id,
        group_id: text(&group, "id")?.into(),
        group_name,
        mart_id: text(&mart, "id")?.into(),
        mart_db: text(&mart, "target_database")?.into(),
        mart_table: text(&mart, "target_table")?.into(),
        instance,
        tenant,
    })
}

type Call = (&'static str, String, Option<Value>);

fn get(path: String) -> Call {
    ("GET", path, None)
}

/// Reads and writes of `t`'s catalog objects by name or id.
fn catalog_calls(t: &Side) -> Vec<Call> {
    let cat = &t.sb.catalog;
    let grant = json!({ "changes": [{ "principal": OWNER, "add": ["SELECT"] }] });
    let creds = json!({ "table_id": t.table_id, "operation": "READ" });
    let permissions = format!("/2.1/unity-catalog/permissions/catalog/{cat}");
    vec![
        get(format!("/2.1/unity-catalog/catalogs/{cat}")),
        get(format!("/2.1/unity-catalog/schemas/{cat}.{}", t.sb.schema)),
        get(format!("/2.1/unity-catalog/tables/{}", t.table)),
        get(permissions.clone()),
        ("PATCH", permissions, Some(grant)),
        get(format!(
            "/2.1/unity-catalog/effective-permissions/catalog/{cat}"
        )),
        (
            "POST",
            "/2.1/unity-catalog/temporary-table-credentials".into(),
            Some(creds),
        ),
        get(format!("/1.0/lake/tables/{}/policies", t.table)),
    ]
}

/// Reads and writes of `t`'s workspace objects by id or name.
fn workspace_calls(t: &Side) -> Vec<Call> {
    let (ws, job) = (&t.ws_id, &t.job_id);
    let members = json!({ "changes": [{ "principal": OWNER, "add": ["MEMBER"] }] });
    vec![
        get(format!("/1.0/lake/jobs/{job}")),
        get(format!("/1.0/lake/jobs/{job}/permissions")),
        ("POST", format!("/1.0/lake/jobs/{job}/cancel"), None),
        get(format!("/1.0/lake/workspaces/{ws}")),
        get(format!("/1.0/lake/workspaces/{ws}/members")),
        (
            "PATCH",
            format!("/1.0/lake/workspaces/{ws}/members"),
            Some(members),
        ),
        get(format!("/1.0/lake/account/workspaces/{ws}/members")),
        get(workspace_events(ws)),
        (
            "POST",
            format!("/1.0/lake/serving/marts/{}/refresh", t.mart_id),
            None,
        ),
        get(format!("/1.0/lake/database-instances/{}", t.instance)),
    ]
}

/// Reads and writes of `t`'s objects by id or name.
fn by_id_calls(t: &Side) -> Vec<Call> {
    let mut calls = catalog_calls(t);
    calls.extend(workspace_calls(t));
    calls
}

/// `prober` reaches none of `target`'s objects by id or name.
async fn check_by_id(prober: &Api, target: &Side) -> Result<()> {
    for (method, path, body) in by_id_calls(target) {
        let reply = prober.call(method, &path, body, &[]).await?;
        ensure_hidden(&format!("{} {method} {path}", prober.token), &reply)?;
    }
    let iceberg = format!(
        "/2.1/unity-catalog/iceberg/v1/catalogs/{}/namespaces/{}/tables/{}",
        target.sb.catalog,
        target.sb.schema,
        target.table.rsplit('.').next().unwrap_or_default()
    );
    let (s, v) = prober.call("GET", &iceberg, None, &[]).await?;
    ensure!(s == 403 || s == 404, "{} loadTable: {s} {v}", prober.token);
    let group = format!("/2.0/preview/scim/v2/Groups/{}", target.group_id);
    let (s, v) = prober.call("GET", &group, None, &[]).await?;
    ensure!(s == 403 || s == 404, "{} getGroup: {s} {v}", prober.token);
    Ok(())
}

/// (path, array key, field, value that must not show).
fn listings(t: &Side) -> Vec<(&'static str, &'static str, &'static str, String)> {
    vec![
        (
            "/2.1/unity-catalog/catalogs",
            "catalogs",
            "name",
            t.sb.catalog.clone(),
        ),
        ("/1.0/lake/jobs", "jobs", "id", t.job_id.clone()),
        ("/1.0/lake/workspaces", "workspaces", "id", t.ws_id.clone()),
        ("/1.0/lake/serving/marts", "marts", "id", t.mart_id.clone()),
        (
            "/1.0/lake/database-instances",
            "database_instances",
            "name",
            t.instance.clone(),
        ),
        (
            "/2.0/preview/scim/v2/Groups",
            "Resources",
            "displayName",
            t.group_name.clone(),
        ),
    ]
}

/// `prober`'s lists show nothing of `target` (a refusal shows nothing too).
async fn check_lists(prober: &Api, target: &Side) -> Result<()> {
    for (path, key, field, value) in listings(target) {
        let (s, v) = prober.call("GET", path, None, &[]).await?;
        if s != 200 {
            continue;
        }
        let items = v[key].as_array().cloned().unwrap_or_default();
        let shown = field_values(&items, field);
        ensure!(
            !shown.contains(&value),
            "{} {path} shows {value}",
            prober.token
        );
    }
    Ok(())
}

/// The account console of `prober` lists none of `target`'s workspaces or events.
async fn check_account_console(prober: &Side, target: &Side, since: i64) -> Result<()> {
    let admin = prober.tenant.admin();
    let all = admin.account_workspaces().await?;
    ensure!(!field_values(&all, "id").contains(&target.ws_id), "{all:?}");
    let filters = [("start_time", since.to_string())];
    let mine = admin.all_audit_events(ACCOUNT_EVENTS, &filters).await?;
    let theirs = target
        .tenant
        .admin()
        .all_audit_events(ACCOUNT_EVENTS, &filters)
        .await?;
    ensure!(!theirs.is_empty() && !mine.is_empty(), "no events");
    let mine_ids = ids(&mine);
    ensure!(
        ids(&theirs).iter().all(|id| !mine_ids.contains(id)),
        "shared events"
    );
    ensure!(
        mine.iter()
            .all(|e| e["workspace_id"] != json!(target.ws_id)),
        "an event of the other account's workspace"
    );
    Ok(())
}

/// Every caller kind of `prober`'s account.
fn callers(prober: &Side) -> Vec<Api> {
    let t = &prober.tenant;
    vec![
        t.admin(),
        t.user(OWNER),
        t.user_in(OWNER, &prober.ws_name),
        t.job(OWNER),
    ]
}

async fn check_side(prober: &Side, target: &Side, since: i64) -> Result<()> {
    for api in callers(prober) {
        check_by_id(&api, target).await?;
        check_lists(&api, target).await?;
    }
    check_account_console(prober, target, since).await
}

/// B's data token reads nothing of A's mart through the gateway.
async fn check_gateway(stack: &Stack, prober: &Side, target: &Side) -> Result<()> {
    let token = prober.tenant.user(OWNER).data_token().await?;
    let sql = format!("SELECT * FROM {}.{}", target.mart_db, target.mart_table);
    let (s, body) = query(&stack.gateway()?, text(&token, "token")?, &sql).await?;
    ensure!(s != 200, "B's data token read A's mart: {body}");
    let sql = format!("SELECT * FROM {}", target.mart_table);
    let (s, body) = query(&stack.gateway()?, text(&token, "token")?, &sql).await?;
    ensure!(s != 200, "B's data token read A's mart by name: {body}");
    Ok(())
}

async fn drop_instance(side: &Side) {
    let path = format!("/1.0/lake/database-instances/{}", side.instance);
    if let Err(e) = side.tenant.user(OWNER).delete_oltp(&path).await {
        eprintln!("could not delete instance {}: {e:#}", side.instance);
    }
}

// covers("AC-TEN-01")
#[tokio::test]
async fn nothing_of_one_account_is_reachable_or_listed_from_another() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let since = now_ms() - 2_000;
    let a = side(stack.create_account("saas", None).await.unwrap())
        .await
        .unwrap();
    let b = side(stack.create_account("saas", None).await.unwrap())
        .await
        .unwrap();

    check_side(&b, &a, since).await.unwrap();
    check_side(&a, &b, since).await.unwrap();
    check_gateway(&stack, &b, &a).await.unwrap();
    // The bootstrap account's principals (old token shapes) see neither.
    for api in [stack.user(OWNER), stack.job(OWNER), stack.account_admin()] {
        check_by_id(&api, &a).await.unwrap();
        check_lists(&api, &b).await.unwrap();
    }
    // Each account still reaches its own objects.
    for s in [&a, &b] {
        let (status, v) = s.tenant.user(OWNER).get_table(&s.table).await.unwrap();
        assert_eq!(status, 200, "{v}");
    }
    drop_instance(&a).await;
    drop_instance(&b).await;
}

// covers("AC-TEN-01")
#[tokio::test]
async fn a_token_mixing_two_accounts_is_unauthenticated() {
    let stack = Stack::up().unwrap();
    let a = stack.create_account("saas", None).await.unwrap();
    let b = stack.create_account("saas", None).await.unwrap();
    let b_ws = workspace_name("e2eisob");
    b.workspace(&b_ws, None, &[OWNER]).await.unwrap();

    let calls = [
        "/1.0/lake/me",
        "/2.1/unity-catalog/catalogs",
        "/1.0/lake/jobs",
    ];
    let mixed = [
        a.user_in(OWNER, &b_ws),
        Api::new(&stack.base, &a.token("devjob", OWNER, &b_ws)),
        Api::new(
            &stack.base,
            &format!("dev:{OWNER}@{}/", unique("e2e-none").replace('_', "-")),
        ),
    ];
    for api in &mixed {
        for path in calls {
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
    // The same workspace with its own account is fine.
    let (s, v) = b
        .user_in(OWNER, &b_ws)
        .call("GET", "/1.0/lake/me", None, &[])
        .await
        .unwrap();
    assert_eq!(s, 200, "{v}");
}
