//! Phase-5 exit criterion AC-TEN-02 (business-spec tenancy, ADR-024): a
//! platform admin provisions an account - metastore, default workspace,
//! system catalog, first admin - and its first admin runs it from the
//! account console. The platform token is refused by every account and
//! workspace operation of the contract, and account tokens by every
//! platform operation: neither kind of session crosses into the other's
//! console (architecture web_app.auth).

use lake_e2e::clients::metastore::Api;
use lake_e2e::clients::platform::ACCOUNTS;
use lake_e2e::harness::contract_ops::{Operation, not_answering, operations};
use lake_e2e::harness::system::{AUDIT, CATALOG, JOB_RUNS, table_state};
use lake_e2e::harness::tenancy::{FIRST_ADMIN, Tenant, ensure_error, field_values, workspace_name};
use lake_e2e::harness::{Stack, unique};
use serde_json::{Value, json};

fn ids(items: &[Value]) -> Vec<String> {
    field_values(items, "id")
}

/// The createAccount response of a new saas account.
fn check_created(tenant: &Tenant) {
    let c = &tenant.created;
    assert_eq!(c["name"], json!(tenant.name), "{c}");
    assert_eq!(c["status"], json!("active"), "{c}");
    assert_eq!(c["deployment_mode"], json!("saas"), "{c}");
    assert!(c["created_at"].as_i64().unwrap_or(0) > 0, "{c}");
    assert!(c["suspended_at"].is_null(), "{c}");
    assert!(
        c["workspace_count"].as_i64().unwrap_or(0) >= 1,
        "the default workspace: {c}"
    );
    assert_eq!(c["quotas"]["max_workspaces"], json!(10), "{c}");
    assert_eq!(c["quotas"]["workspace_creations_per_day"], json!(5), "{c}");
    assert!(c.get("deployment_token").is_none_or(Value::is_null), "{c}");
}

// covers("AC-TEN-02")
#[tokio::test]
async fn a_platform_admin_provisions_an_account_and_its_first_admin_runs_it() {
    let stack = Stack::up().unwrap();
    let platform = stack.platform();
    let tenant = stack.create_account("saas", None).await.unwrap();
    check_created(&tenant);

    let got = platform.get_account(&tenant.id).await.unwrap();
    assert_eq!(got["name"], json!(tenant.name), "{got}");
    let listed = platform.all_accounts(Some("active")).await.unwrap();
    assert!(ids(&listed).contains(&tenant.id), "listAccounts");
    let suspended = platform.all_accounts(Some("suspended")).await.unwrap();
    assert!(!ids(&suspended).contains(&tenant.id), "status filter");

    // The account console: summary, a new workspace, the system catalog.
    let admin = tenant.admin();
    let summary = admin.account_summary().await.unwrap();
    assert_eq!(summary["id"], json!(tenant.id), "{summary}");
    assert_eq!(summary["name"], json!(tenant.name), "{summary}");
    assert_eq!(summary["deployment_mode"], json!("saas"), "{summary}");
    assert_eq!(summary["status"], json!("active"), "{summary}");
    let before = summary["usage"]["workspaces"].as_i64().unwrap();
    assert!(before >= 1, "{summary}");

    let name = workspace_name("e2eprov");
    let ws = tenant.workspace(&name, None, &[]).await.unwrap();
    let all = admin.account_workspaces().await.unwrap();
    assert!(ids(&all).contains(&ws), "listAccountWorkspaces: {all:?}");
    let after = admin.account_summary().await.unwrap();
    assert_eq!(after["usage"]["workspaces"], json!(before + 1), "{after}");
    let me = tenant.user_in(FIRST_ADMIN, &name);
    let (s, v) = me.call("GET", "/1.0/lake/me", None, &[]).await.unwrap();
    assert_eq!(s, 200, "{v}");

    let (s, system) = admin.get_catalog(CATALOG).await.unwrap();
    assert_eq!(s, 200, "the system catalog: {system}");
    let tables = admin.system_tables().await.unwrap();
    assert!(table_state(&tables, AUDIT).is_some(), "{tables}");
    assert!(table_state(&tables, JOB_RUNS).is_some(), "{tables}");

    // Its catalogs are its own: none of the bootstrap account's shows.
    let theirs = unique("e2e_boot");
    stack.admin().create_catalog(&theirs).await.unwrap();
    let (s, cats) = admin
        .call("GET", "/2.1/unity-catalog/catalogs", None, &[])
        .await
        .unwrap();
    assert_eq!(s, 200, "{cats}");
    let names = field_values(cats["catalogs"].as_array().unwrap(), "name");
    assert!(names.contains(&CATALOG.to_string()), "{cats}");
    assert!(!names.contains(&theirs), "{cats}");
}

// covers("AC-TEN-02")
#[tokio::test]
async fn account_names_are_unique_and_only_platform_admins_create_accounts() {
    let stack = Stack::up().unwrap();
    let platform = stack.platform();
    let tenant = stack.create_account("saas", None).await.unwrap();

    let mut again = stack.account_body("saas", None);
    again["name"] = json!(tenant.name);
    let reply = platform.create_account(again).await.unwrap();
    ensure_error("a taken name", &reply, 409, "ALREADY_EXISTS").unwrap();

    for bad in ["E2E-Upper", "e2", "e2e_under_score"] {
        let mut body = stack.account_body("saas", None);
        body["name"] = json!(bad);
        let reply = platform.create_account(body).await.unwrap();
        ensure_error(bad, &reply, 400, "INVALID_PARAMETER_VALUE").unwrap();
    }

    // A devplatform token naming someone who is not a platform admin.
    let stranger = Api::new(&stack.base, &format!("devplatform:{}", unique("nobody")));
    let (s, v) = stranger
        .create_account(stack.account_body("saas", None))
        .await
        .unwrap();
    assert!(s == 401 || s == 403, "{s} {v}");
    let (s, v) = stranger.call("GET", ACCOUNTS, None, &[]).await.unwrap();
    assert!(s == 401 || s == 403, "{s} {v}");
}

fn report(wrong: &[(String, u16, Value)]) -> String {
    wrong
        .iter()
        .map(|(op, s, v)| format!("{op}: HTTP {s} {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Account and workspace operations that take the platform token scheme.
fn account_operations() -> Vec<Operation> {
    let all = operations().unwrap_or_default();
    all.into_iter()
        .filter(|o| !o.is_platform() && o.platform_token)
        .collect()
}

// covers("AC-TEN-02")
#[tokio::test]
async fn the_platform_token_is_refused_by_every_account_and_workspace_operation() {
    let stack = Stack::up().unwrap();
    let tenant = stack.create_account("saas", None).await.unwrap();
    let ops = account_operations();
    assert!(ops.len() > 50, "{} operations", ops.len());
    let wrong = not_answering(&stack.platform(), &ops, 401).await.unwrap();
    assert!(
        wrong.is_empty(),
        "accepted a platform token:\n{}",
        report(&wrong)
    );

    // The same with real ids of the new account.
    let ws = tenant.admin().account_workspaces().await.unwrap();
    let ws = ws[0]["id"].as_str().unwrap();
    let platform = stack.platform();
    for path in [
        format!("/1.0/lake/workspaces/{ws}/members"),
        format!("/1.0/lake/account/workspaces/{ws}/members"),
        format!("/1.0/lake/workspaces/{ws}/audit-events"),
        "/2.1/unity-catalog/catalogs/system".to_string(),
    ] {
        let reply = platform.call("GET", &path, None, &[]).await.unwrap();
        ensure_error(&path, &reply, 401, "UNAUTHENTICATED").unwrap();
    }
}

// covers("AC-TEN-02")
#[tokio::test]
async fn account_tokens_are_refused_by_every_platform_operation() {
    let stack = Stack::up().unwrap();
    let tenant = stack.create_account("saas", None).await.unwrap();
    let ops: Vec<Operation> = operations()
        .unwrap()
        .into_iter()
        .filter(|o| o.is_platform() && o.platform_token)
        .collect();
    assert!(ops.len() >= 6, "{ops:?}");
    let callers = [
        tenant.admin(),
        tenant.job(FIRST_ADMIN),
        stack.account_admin(),
        stack.admin(),
    ];
    for caller in &callers {
        let wrong = not_answering(caller, &ops, 401).await.unwrap();
        assert!(
            wrong.is_empty(),
            "{} reached the platform API:\n{}",
            caller.token,
            report(&wrong)
        );
    }
    // Its own record, by id: still refused, and nothing changes.
    let admin = tenant.admin();
    let path = format!("{ACCOUNTS}/{}", tenant.id);
    let reply = admin.call("GET", &path, None, &[]).await.unwrap();
    ensure_error("getAccount", &reply, 401, "UNAUTHENTICATED").unwrap();
    let body = json!({ "quotas": { "max_workspaces": 1000 } });
    let reply = admin.call("PATCH", &path, Some(body), &[]).await.unwrap();
    ensure_error("updateAccount", &reply, 401, "UNAUTHENTICATED").unwrap();
    let got = stack.platform().get_account(&tenant.id).await.unwrap();
    assert_eq!(got["quotas"]["max_workspaces"], json!(10), "{got}");
}
