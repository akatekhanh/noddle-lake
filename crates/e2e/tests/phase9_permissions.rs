//! Phase-9 exit criteria (architecture rollout.phase_9), identity half:
//! AC-ID-01, AC-ID-02 and AC-PERM-10 in saas, hybrid and byoc, and secrets
//! that only the data plane's gateway ever holds.
//!
//! - AC-ID-01: a SCIM service principal gets a client secret shown once,
//!   exchanges it for an OAuth token that calls the API as the principal; a
//!   member with SERVICE_PRINCIPAL_MANAGER alone cannot set a workflow's
//!   run-as to it, with SERVICE_PRINCIPAL_USER it can; deactivated, its
//!   token is refused.
//! - AC-PERM-10: the permissions API replaces (PUT) and adds (PATCH) the ACL
//!   of a secret scope with that type's levels only, shows the workspace
//!   admins' inherited MANAGE with its source and keeps it, and serves
//!   levels for every workspace object type.
//! - secrets: a value put through the query gateway is listed by name and
//!   never appears in any control-plane table.
//! - AC-ID-02 (last: assignments change the workspace): SQL_ACCESS alone
//!   opens query history but not jobs or workflows; no access entitlement
//!   refuses every call.

use anyhow::{Result, ensure};
use lake_e2e::clients::data_plane::Gateway;
use lake_e2e::clients::lake::{COMPUTES, WORKFLOWS, expect, oauth_token, ok};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::leaks::{ensure_absent, ensure_present};
use lake_e2e::harness::phase5::text;
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::{Stack, exclusive, unique};
use serde_json::{Value, json};

const OWNER: &str = "e2e_id_owner";
const RUNNER: &str = "e2e_id_runner";
const PEER: &str = "e2e_id_peer";
const SQL_ONLY: &str = "e2e_id_sqlonly";
const NO_ACCESS: &str = "e2e_id_noaccess";
const SPS: &str = "/2.0/preview/scim/v2/ServicePrincipals";
const LAKE: &str = "/1.0/lake";

fn workflow(name: &str, run_as: &str) -> Value {
    json!({ "name": name, "run_as": run_as,
            "tasks": [{ "key": "a", "kind": "sql", "sql": "SELECT 1", "catalog": "main" }] })
}

/// Puts `role` for `principals` (e.g. `users/x`) in the SP's rule set.
async fn set_roles(site: &Site, app: &str, role: &str, principals: &[String]) -> Result<()> {
    let admin = site.admin();
    let name = format!(
        "accounts/{}/servicePrincipals/{app}/ruleSets/default",
        site.tenant.id
    );
    let path = format!("{LAKE}/access-control/rule-sets?name={name}");
    let current = ok("getRuleSet", admin.get(&path).await?)?;
    let body = json!({ "name": name, "etag": current["etag"],
                       "grant_rules": [{ "role": role, "principals": principals }] });
    ok("updateRuleSet", admin.put(&path, body).await?)?;
    Ok(())
}

/// AC-ID-01.
async fn service_principal(site: &Site) -> Result<()> {
    let admin = site.admin();
    let sp = expect(
        "createServicePrincipal",
        admin
            .post(SPS, json!({ "displayName": unique("sp") }))
            .await?,
        201,
    )?;
    let id = text(&sp, "id")?.to_string();
    let app = text(&sp, "applicationId")?.to_string();
    let secrets = format!("{LAKE}/service-principals/{id}/secrets");
    let issued = ok(
        "createServicePrincipalSecret",
        admin.post(&secrets, json!({})).await?,
    )?;
    let secret = text(&issued, "secret")?.to_string();
    let listed = ok("listServicePrincipalSecrets", admin.get(&secrets).await?)?;
    ensure!(
        !listed.to_string().contains(&secret),
        "shown once: {listed}"
    );
    ensure_absent(&site.control_dbs, &secret, "a client secret").await?;

    let base = &site.tenant.base;
    let (s, v) = oauth_token(base, &app, "lsp_0_nope", &site.workspace_id).await?;
    ensure!(s == 401, "a wrong secret: HTTP {s} {v}");
    let (s, token) = oauth_token(base, &app, &secret, &site.workspace_id).await?;
    ensure!(s == 200, "issueOAuthToken: HTTP {s} {token}");
    let access = text(&token, "access_token")?.to_string();
    ensure!(access.starts_with("oauth:"), "{token}");
    // The SP joins the workspace through an assignment.
    let assign = format!("{LAKE}/workspaces/{}/assignments/{app}", site.workspace_id);
    let body = json!({ "entitlements": ["WORKSPACE_ACCESS"] });
    ok("assign the SP", admin.put(&assign, body).await?)?;
    // With assignments in place, unassigned members keep only the
    // defaults: the owner keeps creating computes by its own assignment.
    let owner = assign.replace(&app, OWNER);
    let body =
        json!({ "entitlements": ["WORKSPACE_ACCESS", "SQL_ACCESS", "ALLOW_COMPUTE_CREATE"] });
    ok("assign the owner", admin.put(&owner, body).await?)?;
    let as_sp = Api::new(base, &access);
    let me = ok(
        "getCurrentPrincipal as the SP",
        as_sp.get(&format!("{LAKE}/me")).await?,
    )?;
    ensure!(
        me.to_string().contains(&app),
        "the token acts as the SP: {me}"
    );

    run_as_needs_user_role(site, &app).await?;
    let off = json!({ "Operations": [{ "op": "replace", "path": "active", "value": false }] });
    ok(
        "deactivate",
        admin.patch(&format!("{SPS}/{id}"), off).await?,
    )?;
    let (s, v) = as_sp.get(&format!("{LAKE}/me")).await?;
    ensure!(s == 401, "a deactivated SP's token: HTTP {s} {v}");
    Ok(())
}

/// Run-as the SP: SERVICE_PRINCIPAL_USER, not MANAGER alone.
async fn run_as_needs_user_role(site: &Site, app: &str) -> Result<()> {
    let runner = site.user(RUNNER);
    let who = vec![format!("users/{RUNNER}")];
    set_roles(site, app, "SERVICE_PRINCIPAL_MANAGER", &who).await?;
    let (s, v) = runner
        .post(WORKFLOWS, workflow(&unique("assp"), app))
        .await?;
    ensure!(s == 403, "SERVICE_PRINCIPAL_MANAGER alone: HTTP {s} {v}");
    set_roles(site, app, "SERVICE_PRINCIPAL_USER", &who).await?;
    let made = expect(
        "createWorkflow run as the SP",
        runner
            .post(WORKFLOWS, workflow(&unique("assp"), app))
            .await?,
        201,
    )?;
    ensure!(made["run_as"] == json!(app), "{made}");
    Ok(())
}

fn direct(acl: &Value) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = acl["access_control_list"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|e| {
            let p = e["principal"].as_str().unwrap_or_default().to_string();
            e["all_permissions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|l| l["inherited"] != json!(true))
                .map(move |l| {
                    (
                        p.clone(),
                        l["permission_level"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    v.sort();
    v
}

fn inherited_manage(acl: &Value) -> bool {
    acl["access_control_list"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|e| {
            e["all_permissions"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|l| {
                    l["inherited"] == json!(true)
                        && l["permission_level"] == json!("MANAGE")
                        && l["inherited_from_object"]
                            .to_string()
                            .contains("workspace-admins")
                })
        })
}

fn entries(list: &[(&str, &str)]) -> Value {
    let items: Vec<Value> = list
        .iter()
        .map(|(p, l)| json!({ "principal": p, "permission_level": l }))
        .collect();
    json!({ "access_control_list": items })
}

/// AC-PERM-10 on a new secret scope; returns its id.
async fn scope_acl(site: &Site) -> Result<String> {
    let owner = site.user(OWNER);
    let scope = ok(
        "createSecretScope",
        owner
            .post(
                &format!("{LAKE}/secret-scopes"),
                json!({ "name": unique("scope") }),
            )
            .await?,
    )?;
    let scope_id = text(&scope, "id")?.to_string();
    let path = format!("{LAKE}/permissions/secret-scopes/{scope_id}");
    let put = [(PEER, "READ"), (RUNNER, "WRITE")];
    let after = ok("setPermissions", owner.put(&path, entries(&put)).await?)?;
    let want: Vec<(String, String)> = put
        .iter()
        .map(|(p, l)| (p.to_string(), l.to_string()))
        .collect();
    ensure!(
        direct(&after) == want,
        "PUT replaces (the creator too): {after}"
    );
    ensure!(
        inherited_manage(&after),
        "admins' inherited MANAGE: {after}"
    );
    let admin = site.admin();
    let added = ok(
        "updatePermissions",
        admin.patch(&path, entries(&[(OWNER, "MANAGE")])).await?,
    )?;
    ensure!(direct(&added).len() == 3, "PATCH only adds: {added}");
    let (s, v) = admin.put(&path, entries(&[(PEER, "CAN_USE")])).await?;
    ensure!(s == 400, "another type's level: HTTP {s} {v}");
    let (s, v) = site.user(PEER).get(&path).await?;
    ensure!(s == 403, "READ does not read the ACL: HTTP {s} {v}");
    let emptied = ok("setPermissions []", admin.put(&path, entries(&[])).await?)?;
    ensure!(inherited_manage(&emptied), "admins keep MANAGE: {emptied}");
    ok(
        "restore",
        admin.put(&path, entries(&[(OWNER, "MANAGE")])).await?,
    )?;
    Ok(scope_id)
}

/// AC-PERM-10: levels for every workspace object type; a delegated type
/// keeps its owner through PUT.
async fn object_types(site: &Site, scope_id: &str) -> Result<()> {
    let owner = site.user(OWNER);
    let admin = site.admin();
    let compute = ok(
        "createCompute",
        owner.post(COMPUTES, json!({ "name": unique("c").replace('_', "-"), "engine": "duckdb", "kind": "job_pool" })).await?,
    )?;
    let wf = ok(
        "createWorkflow",
        owner
            .post(WORKFLOWS, workflow(&unique("wf"), OWNER))
            .await?,
    )?;
    let objects = [
        ("computes", text(&compute, "id")?.to_string()),
        ("workflows", text(&wf, "id")?.to_string()),
        ("secret-scopes", scope_id.to_string()),
        ("tokens", site.workspace_id.clone()),
    ];
    for (kind, id) in &objects {
        let levels = ok(
            kind,
            admin
                .get(&format!("{LAKE}/permissions/{kind}/{id}/permission-levels"))
                .await?,
        )?;
        ensure!(
            !levels["permission_levels"]
                .as_array()
                .is_none_or(Vec::is_empty),
            "{kind}: {levels}"
        );
    }
    let compute_acl = format!("{LAKE}/permissions/computes/{}", objects[0].1);
    let replaced = ok(
        "setPermissions computes",
        owner
            .put(&compute_acl, entries(&[(PEER, "CAN_USE")]))
            .await?,
    )?;
    let levels = direct(&replaced);
    ensure!(
        levels.contains(&(PEER.into(), "CAN_USE".into())),
        "{replaced}"
    );
    ensure!(
        levels.iter().any(|(_, l)| l == "IS_OWNER"),
        "the owner stays: {replaced}"
    );
    Ok(())
}

/// A secret through the data plane's query gateway: listed by name, its
/// value in no control-plane table.
async fn gateway_secret(site: &Site, scope_id: &str) -> Result<()> {
    let owner = site.user(OWNER);
    let value = unique("secretvalue");
    let key = unique("apikey");
    let gw = Gateway::new(&site.gateway, &site.data_token(OWNER).await?);
    let (s, v) = gw.put_secret(scope_id, &key, &value).await?;
    ensure!((200..300).contains(&s), "putSecret: HTTP {s} {v}");
    let listed = ok(
        "listSecrets",
        owner
            .get(&format!("{LAKE}/secret-scopes/{scope_id}/secrets"))
            .await?,
    )?;
    ensure!(listed.to_string().contains(&key), "{listed}");
    ensure!(!listed.to_string().contains(&value), "{listed}");
    ensure_present(&site.control_dbs[0], &key).await?;
    ensure_absent(&site.control_dbs, &value, "a secret value").await?;
    let (s, v) = owner
        .put(
            &format!("{LAKE}/secret-scopes/{scope_id}/secrets"),
            json!({ "key": "k", "value": "v" }),
        )
        .await?;
    ensure!(
        s >= 400,
        "the control plane takes no secret value: HTTP {s} {v}"
    );
    Ok(())
}

/// AC-ID-02.
async fn entitlements(site: &Site) -> Result<()> {
    let admin = site.admin();
    let assign = |who: &str| format!("{LAKE}/workspaces/{}/assignments/{who}", site.workspace_id);
    let sql = json!({ "entitlements": ["SQL_ACCESS"] });
    ok(
        "assign SQL_ACCESS",
        admin.put(&assign(SQL_ONLY), sql).await?,
    )?;
    let none = json!({ "entitlements": ["ALLOW_COMPUTE_CREATE"] });
    ok(
        "assign no access",
        admin.put(&assign(NO_ACCESS), none).await?,
    )?;

    let sql_only = site.user(SQL_ONLY);
    let (s, v) = sql_only.get(&format!("{LAKE}/query-history")).await?;
    ensure!(s == 200, "SQL_ACCESS opens query history: HTTP {s} {v}");
    let (s, v) = sql_only.get(WORKFLOWS).await?;
    ensure!(s == 403, "SQL_ACCESS alone: workflows: HTTP {s} {v}");
    let (s, v) = sql_only.submit_sql_on("main", "SELECT 1", None).await?;
    ensure!(s == 403, "SQL_ACCESS alone: jobs: HTTP {s} {v}");
    let blocked = site.user(NO_ACCESS);
    for path in [
        "/2.1/unity-catalog/catalogs".to_string(),
        format!("{LAKE}/query-history"),
        WORKFLOWS.to_string(),
        COMPUTES.to_string(),
    ] {
        let (s, v) = blocked.get(&path).await?;
        ensure!(s == 403, "no access entitlement: {path}: HTTP {s} {v}");
        ensure!(v.to_string().contains("PERMISSION_DENIED"), "{v}");
    }
    let (s, _) = site.user(OWNER).get(WORKFLOWS).await?;
    ensure!(s == 200, "an unassigned member keeps the defaults");
    Ok(())
}

async fn suite(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    let stack = Stack::up()?;
    let members = [OWNER, RUNNER, PEER, SQL_ONLY, NO_ACCESS];
    let opts = SiteOptions {
        members: members.iter().map(|m| m.to_string()).collect(),
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, mode, opts).await?;
    service_principal(&site).await?;
    let scope = scope_acl(&site).await?;
    object_types(&site, &scope).await?;
    gateway_secret(&site, &scope).await?;
    entitlements(&site).await?;
    Ok(())
}

// covers("AC-ID-01")
// covers("AC-ID-02")
// covers("AC-PERM-10")
#[tokio::test]
async fn identities_entitlements_and_acls_hold_in_saas() {
    suite(SiteMode::Saas).await.unwrap();
}

// covers("AC-ID-01")
// covers("AC-ID-02")
// covers("AC-PERM-10")
#[tokio::test]
async fn identities_entitlements_and_acls_hold_in_hybrid() {
    suite(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-ID-01")
// covers("AC-ID-02")
// covers("AC-PERM-10")
#[tokio::test]
async fn identities_entitlements_and_acls_hold_in_byoc() {
    suite(SiteMode::Byoc).await.unwrap();
}
