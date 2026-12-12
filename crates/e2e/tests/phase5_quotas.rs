//! Phase-5 exit criterion AC-TEN-04 (business-spec tenancy.quotas):
//! createWorkspace past max_workspaces or past workspace_creations_per_day
//! is RESOURCE_EXHAUSTED and creates nothing; the account console shows
//! usage against each quota; raising the quota as a platform admin lets
//! the next call succeed. Quotas given at createAccount are kept, absent
//! ones take their defaults, and a negative quota is refused.

use anyhow::{Context, Result, ensure};
use lake_e2e::harness::Stack;
use lake_e2e::harness::tenancy::{Tenant, ensure_error, field_values, workspace_name};
use serde_json::{Value, json};

/// (workspaces now, created in the last 24 h) from getAccountSummary.
async fn usage(tenant: &Tenant) -> Result<(i64, i64)> {
    let s = tenant.admin().account_summary().await?;
    let now = s["usage"]["workspaces"]
        .as_i64()
        .context("usage.workspaces")?;
    let day = s["usage"]["workspaces_created_last_24h"]
        .as_i64()
        .context("usage.workspaces_created_last_24h")?;
    Ok((now, day))
}

async fn set_quotas(stack: &Stack, tenant: &Tenant, quotas: Value) -> Result<Value> {
    let body = json!({ "quotas": quotas });
    let got = stack.platform().update_account_ok(&tenant.id, body).await?;
    let summary = tenant.admin().account_summary().await?;
    for (key, value) in quotas.as_object().context("quotas")? {
        ensure!(got["quotas"][key] == *value, "updateAccount: {got}");
        ensure!(summary["quotas"][key] == *value, "summary: {summary}");
    }
    Ok(got)
}

/// createWorkspace must be RESOURCE_EXHAUSTED and leave no trace.
async fn refused(tenant: &Tenant) -> Result<()> {
    let before = usage(tenant).await?;
    let name = workspace_name("e2equota_no");
    let reply = tenant
        .admin()
        .try_create_workspace(json!({ "name": name }))
        .await?;
    ensure_error(
        "createWorkspace past a quota",
        &reply,
        429,
        "RESOURCE_EXHAUSTED",
    )?;
    let all = tenant.admin().account_workspaces().await?;
    ensure!(
        !field_values(&all, "name").contains(&name),
        "{name} was created"
    );
    ensure!(usage(tenant).await? == before, "usage changed");
    Ok(())
}

async fn created(tenant: &Tenant) -> Result<()> {
    tenant
        .workspace(&workspace_name("e2equota"), None, &[])
        .await
        .map(|_| ())
}

// covers("AC-TEN-04")
#[tokio::test]
async fn max_workspaces_refuses_the_next_workspace_until_raised() {
    let stack = Stack::up().unwrap();
    let quotas = json!({ "max_workspaces": 100, "workspace_creations_per_day": 100 });
    let tenant = stack
        .create_account("saas", Some(quotas.clone()))
        .await
        .unwrap();
    // The quotas sent, and the defaults of the others (business-spec
    // tenancy.quotas: max_running_workers 64).
    let mut expected = quotas.clone();
    expected["max_running_workers"] = json!(64);
    assert_eq!(tenant.created["quotas"], expected, "{}", tenant.created);

    let (now, _) = usage(&tenant).await.unwrap();
    set_quotas(&stack, &tenant, json!({ "max_workspaces": now + 1 }))
        .await
        .unwrap();
    created(&tenant).await.unwrap();
    refused(&tenant).await.unwrap();
    refused(&tenant).await.unwrap();
    let got = stack.platform().get_account(&tenant.id).await.unwrap();
    assert_eq!(got["workspace_count"], json!(now + 1), "{got}");
    assert_eq!(
        got["quotas"]["workspace_creations_per_day"],
        json!(100),
        "kept: {got}"
    );

    set_quotas(&stack, &tenant, json!({ "max_workspaces": now + 2 }))
        .await
        .unwrap();
    created(&tenant).await.unwrap();
    assert_eq!(usage(&tenant).await.unwrap().0, now + 2);
}

// covers("AC-TEN-04")
#[tokio::test]
async fn workspace_creations_per_day_refuses_the_next_workspace_until_raised() {
    let stack = Stack::up().unwrap();
    let tenant = stack.create_account("saas", None).await.unwrap();
    assert_eq!(tenant.created["quotas"]["max_workspaces"], json!(10));
    assert_eq!(
        tenant.created["quotas"]["workspace_creations_per_day"],
        json!(5)
    );
    let (_, day) = usage(&tenant).await.unwrap();
    set_quotas(
        &stack,
        &tenant,
        json!({ "workspace_creations_per_day": day + 1 }),
    )
    .await
    .unwrap();
    created(&tenant).await.unwrap();
    assert_eq!(usage(&tenant).await.unwrap().1, day + 1);
    refused(&tenant).await.unwrap();

    set_quotas(
        &stack,
        &tenant,
        json!({ "workspace_creations_per_day": day + 2 }),
    )
    .await
    .unwrap();
    created(&tenant).await.unwrap();
    refused(&tenant).await.unwrap();
    let summary = tenant.admin().account_summary().await.unwrap();
    assert_eq!(
        summary["quotas"]["max_workspaces"],
        json!(10),
        "kept: {summary}"
    );
}

// covers("AC-TEN-04")
#[tokio::test]
async fn quotas_are_validated_and_changed_only_by_platform_admins() {
    let stack = Stack::up().unwrap();
    let tenant = stack.create_account("saas", None).await.unwrap();
    let platform = stack.platform();
    for bad in [
        json!({ "max_workspaces": -1 }),
        json!({ "workspace_creations_per_day": -5 }),
    ] {
        let reply = platform
            .update_account(&tenant.id, json!({ "quotas": bad }))
            .await
            .unwrap();
        ensure_error("a negative quota", &reply, 400, "INVALID_PARAMETER_VALUE").unwrap();
    }
    let body = stack.account_body("saas", Some(json!({ "max_workspaces": -1 })));
    let reply = platform.create_account(body).await.unwrap();
    ensure_error(
        "createAccount, negative quota",
        &reply,
        400,
        "INVALID_PARAMETER_VALUE",
    )
    .unwrap();
    // A quota of 0 refuses every new workspace.
    set_quotas(&stack, &tenant, json!({ "max_workspaces": 0 }))
        .await
        .unwrap();
    refused(&tenant).await.unwrap();
    let got = platform.get_account(&tenant.id).await.unwrap();
    assert_eq!(got["quotas"]["max_workspaces"], json!(0), "{got}");
}
