//! Console support against the dev stack: getCurrentPrincipal,
//! getEffectivePermissions, getSchema, listAccountWorkspaces,
//! listAccountWorkspaceMembers, getDataPlanes.

#![cfg(test)]

mod common;

use std::time::Duration;

use common::agent::FakeAgent;
use common::pki::Pki;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const GROUPS: &str = "/2.0/preview/scim/v2/Groups";

fn job_in(who: &str, ws: &str) -> String {
    format!("{}@{ws}", job(who))
}

fn effective_path(securable: &str, name: &str, principal: Option<&str>) -> String {
    let base = format!("/2.1/unity-catalog/effective-permissions/{securable}/{name}");
    match principal {
        Some(p) => format!("{base}?principal={p}"),
        None => base,
    }
}

/// privilege -> source kinds, from an effective-permissions answer.
fn held(v: &Value) -> Vec<(String, Vec<String>)> {
    v["privileges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let kinds = p["sources"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["kind"].as_str().unwrap().to_string())
                .collect();
            (p["privilege"].as_str().unwrap().to_string(), kinds)
        })
        .collect()
}

fn holds(v: &Value, privilege: &str) -> bool {
    held(v).iter().any(|(p, _)| p == privilege)
}

#[tokio::test]
async fn me_describes_the_caller_from_the_directory_and_the_authorizer() {
    let srv = Server::start().await;
    let sfx = unique();
    let bob = format!("bob-{sfx}");
    let (s, v) = srv.get(&job(&bob), "/1.0/lake/me").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["name"], bob.as_str());
    assert_eq!(v["account_admin"], false);
    let default = v["workspaces"].as_array().unwrap();
    assert!(
        default
            .iter()
            .any(|w| w["name"] == "default" && w["level"] == "MEMBER"),
        "{v}"
    );

    let ws_name = format!("w{sfx}");
    let ws = srv.workspace(&ws_name).await;
    srv.add_member(&ws, &bob, "WORKSPACE_ADMIN").await;
    let group = format!("g{sfx}");
    let body = json!({ "displayName": group, "members": [{ "value": bob }] });
    let (s, v) = srv.post(&admin(), GROUPS, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");

    let (s, v) = srv.get(&job_in(&bob, &ws_name), "/1.0/lake/me").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["workspace_id"], ws.as_str());
    let mine = v["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == ws.as_str())
        .cloned();
    assert_eq!(
        mine.map(|w| w["level"].clone()),
        Some(json!("WORKSPACE_ADMIN"))
    );
    assert!(
        v["groups"].as_array().unwrap().contains(&json!(group)),
        "{v}"
    );

    let (_, v) = srv.get(&admin(), "/1.0/lake/me").await;
    assert_eq!(v["account_admin"], true, "{v}");
}

#[tokio::test]
async fn get_schema_follows_the_list_schemas_visibility() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, bob) = (format!("owner-{sfx}"), format!("bob-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    let path = format!("/2.1/unity-catalog/schemas/{c}.s");
    let (s, v) = srv.get(&job(&owner), &path).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (
            v["catalog_name"].as_str(),
            v["name"].as_str(),
            v["full_name"].clone()
        ),
        (Some(c.as_str()), Some("s"), json!(format!("{c}.s")))
    );
    assert_eq!(v["owner"], owner.as_str());
    assert!(v["created_at"].as_i64().is_some());

    // business-spec errors: not browsable is NOT_FOUND, as a missing schema.
    let (s, v) = srv.get(&job(&bob), &path).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    srv.grant(
        &job(&owner),
        ("schema", &format!("{c}.s")),
        &bob,
        &["USE SCHEMA"],
    )
    .await;
    let (s, _) = srv.get(&job(&bob), &path).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "USE SCHEMA needs USE CATALOG");
    srv.grant(&job(&owner), ("catalog", &c), &bob, &["USE CATALOG"])
        .await;
    let (s, v) = srv.get(&job(&bob), &path).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = srv
        .get(
            &job(&owner),
            &format!("/2.1/unity-catalog/schemas/{c}.nope"),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// Catalog c_<sfx>.s.t of `owner`; `bob` reaches t's data through group `g`
/// (SELECT on the schema) and his own USE grants.
async fn shared_through_a_group(srv: &Server, owner: &str, bob: &str, sfx: &str) -> String {
    let c = srv.catalog(owner, sfx).await;
    srv.table(&job(owner), &c, "s", "t").await;
    let group = format!("g{sfx}");
    let body = json!({ "displayName": group, "members": [{ "value": bob }] });
    let (s, v) = srv.post(&admin(), GROUPS, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let schema = format!("{c}.s");
    srv.grant(&job(owner), ("schema", &schema), &group, &["SELECT"])
        .await;
    srv.grant(
        &job(owner),
        ("catalog", &c),
        bob,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    c
}

#[tokio::test]
async fn effective_permissions_explain_grants_groups_and_ownership() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, bob) = (format!("owner-{sfx}"), format!("bob-{sfx}"));
    let c = shared_through_a_group(&srv, &owner, &bob, &sfx).await;
    let table = format!("{c}.s.t");

    let (s, v) = srv
        .get(&job(&bob), &effective_path("table", &table, None))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["principal"], bob.as_str());
    assert_eq!(
        held(&v),
        vec![("SELECT".to_string(), vec!["INHERITED".to_string()])]
    );
    let source = &v["privileges"][0]["sources"][0];
    assert_eq!(source["group"], format!("g{sfx}"));
    assert_eq!(source["full_name"], format!("{c}.s"));

    let (s, _) = srv
        .get(&job(&bob), &effective_path("table", &table, Some(&owner)))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "asking about others needs MANAGE");
    let (s, v) = srv
        .get(&job(&owner), &effective_path("table", &table, Some(&bob)))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(holds(&v, "SELECT") && !holds(&v, "MODIFY"), "{v}");

    let (_, v) = srv
        .get(&job(&owner), &effective_path("catalog", &c, None))
        .await;
    let manage = held(&v).into_iter().find(|(p, _)| p == "MANAGE");
    assert_eq!(
        manage.map(|(_, k)| k),
        Some(vec!["OWNERSHIP".to_string()]),
        "{v}"
    );
}

// A grant whose USE requirements are missing is not effective.
#[tokio::test]
async fn effective_permissions_honour_requirements_and_bindings() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, bob) = (format!("owner-{sfx}"), format!("bob-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    let table = format!("{c}.s.t");
    srv.grant(&job(&owner), ("table", &table), &bob, &["SELECT"])
        .await;
    let (_, v) = srv
        .get(&job(&bob), &effective_path("table", &table, None))
        .await;
    assert!(!holds(&v, "SELECT"), "no USE CATALOG / USE SCHEMA yet: {v}");
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &bob,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    let (_, v) = srv
        .get(&job(&bob), &effective_path("table", &table, None))
        .await;
    assert!(holds(&v, "SELECT"), "{v}");

    let ws_name = format!("w{sfx}");
    let ws = srv.workspace(&ws_name).await;
    srv.add_member(&ws, &bob, "MEMBER").await;
    let path = effective_path("table", &table, None);
    let (_, v) = srv.get(&job_in(&bob, &ws_name), &path).await;
    assert!(
        holds(&v, "SELECT"),
        "an open catalog reaches every workspace: {v}"
    );
    let body = json!({ "isolation_mode": "ISOLATED" });
    let (s, v) = srv
        .patch(
            &job(&owner),
            &format!("/2.1/unity-catalog/catalogs/{c}"),
            body,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.get(&job_in(&bob, &ws_name), &path).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        held(&v).is_empty(),
        "an unbound workspace reaches nothing: {v}"
    );
}

#[tokio::test]
async fn account_workspaces_are_for_account_admins() {
    let srv = Server::start().await;
    let sfx = unique();
    let (bob, carol) = (format!("bob-{sfx}"), format!("carol-{sfx}"));
    let ws_name = format!("w{sfx}");
    let ws = srv.workspace(&ws_name).await;
    srv.add_member(&ws, &bob, "MEMBER").await;
    srv.add_member(&ws, &carol, "WORKSPACE_ADMIN").await;
    let (s, v) = srv.get(&admin(), "/1.0/lake/account/workspaces").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mine = v["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == ws.as_str())
        .cloned()
        .unwrap();
    assert_eq!(mine["name"], ws_name.as_str());
    // The creator (admin) plus bob and carol; admin and carol administer it.
    assert_eq!(
        (mine["member_count"].clone(), mine["admin_count"].clone()),
        (json!(3), json!(2))
    );
    let (s, v) = srv.get(&job(&bob), "/1.0/lake/account/workspaces").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
}

/// Principals of a members list, in order.
fn principals(v: &Value) -> Vec<String> {
    v["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["principal"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn account_admins_list_members_of_workspaces_they_are_not_in() {
    let srv = Server::start().await;
    let sfx = unique();
    let (bob, carol) = (format!("bob-{sfx}"), format!("carol-{sfx}"));
    let ws = srv.workspace(&format!("w{sfx}")).await;
    srv.add_member(&ws, &bob, "MEMBER").await;
    srv.add_member(&ws, &carol, "WORKSPACE_ADMIN").await;
    // carol removes the creator, so the account admin is no longer a member.
    let members = format!("/1.0/lake/workspaces/{ws}/members");
    let body = json!({ "changes": [{ "principal": ADMIN, "remove": ["WORKSPACE_ADMIN"] }] });
    let (s, v) = srv.patch(&job(&carol), &members, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.get(&admin(), &members).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "not a member: {v}");

    let account_view = format!("/1.0/lake/account/workspaces/{ws}/members");
    let (s, v) = srv.get(&admin(), &account_view).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(principals(&v), [bob.clone(), carol]);
    assert_eq!(v["members"][0]["roles"], json!(["MEMBER"]));

    let (s, v) = srv.get(&job(&bob), &account_view).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "a member is not an account admin: {v}"
    );
}

async fn agents(srv: &Server) -> Vec<Value> {
    let (s, v) = srv.get(&admin(), "/1.0/lake/account/data-planes").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let mode = v["deployment_mode"].as_str().unwrap();
    assert!(["saas", "hybrid"].contains(&mode), "{v}");
    v["agents"].as_array().unwrap().clone()
}

/// Poll the agent list until `done` holds (the stream reports asynchronously).
async fn agents_until(srv: &Server, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let mut list = Vec::new();
    for _ in 0..50 {
        list = agents(srv).await;
        if done(&list) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    list
}

#[tokio::test]
async fn data_planes_list_connected_agents_for_account_admins() {
    let pki = Pki::new();
    let cn = format!("agent-{}", unique());
    let srv = Server::start_with(Options {
        agent_tls: Some(pki.server_files()),
        lease_secs: Some(30),
        managed_agents: vec![cn.clone()],
        ..Default::default()
    })
    .await;
    let agent = FakeAgent::connect(srv.agent_port, &pki, &cn).await;
    agent.heartbeat(&[]).await;
    let mine = |l: &[Value]| l.iter().find(|a| a["agent_id"] == cn.as_str()).cloned();
    let list = agents_until(&srv, |l| {
        mine(l).is_some_and(|a| a["last_heartbeat_at"].is_i64())
    })
    .await;
    let a = mine(&list).unwrap_or_else(|| panic!("{cn} not listed: {list:?}"));
    assert_eq!(a["version"], "test");
    assert_eq!(a["capabilities"], json!(["duckdb"]));
    assert!(
        a["connected_at"].is_i64() && a["last_heartbeat_at"].is_i64(),
        "{a}"
    );
    assert_eq!(
        (a["free_slots"].clone(), a["running_jobs"].clone()),
        (json!(0), json!(0))
    );
    let keys: Vec<&String> = a.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 7, "health only: {keys:?}");

    let (s, v) = srv
        .get(
            &job(&format!("bob-{}", unique())),
            "/1.0/lake/account/data-planes",
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");

    drop(agent);
    let list = agents_until(&srv, |l| mine(l).is_none()).await;
    assert!(
        mine(&list).is_none(),
        "a closed stream leaves the list: {list:?}"
    );
}
