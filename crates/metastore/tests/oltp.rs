//! Operational Postgres control against the real stack (OpenFGA, Postgres
//! under RLS): who may create a synced table, the policy refusal, and the
//! workspace scope of database instances.

#![cfg(test)]

mod common;

use chrono::Utc;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const INSTANCES: &str = "/1.0/lake/database-instances";
const SYNCED: &str = "/1.0/lake/synced-tables";

/// Commit snapshot `id` to c.s.t through the Iceberg REST surface.
async fn commit_snapshot(srv: &Server, token: &str, c: &str, id: i64) {
    let body = json!({
        "requirements": [],
        "updates": [
            { "action": "add-snapshot", "snapshot": {
                "snapshot-id": id,
                "sequence-number": id,
                "timestamp-ms": Utc::now().timestamp_millis(),
                "manifest-list": format!("s3://lake/test/snap-{id}.avro"),
                "summary": { "operation": "append" },
                "schema-id": 0
            }},
            { "action": "set-snapshot-ref", "ref-name": "main", "type": "branch", "snapshot-id": id }
        ]
    });
    let (s, v) = srv
        .post(token, &format!("{}/t", tables_path(c, "s")), body)
        .await;
    assert_eq!(s, StatusCode::OK, "commit snapshot: {v}");
}

async fn instance(srv: &Server, token: &str, name: &str) -> Value {
    let (s, v) = srv.post(token, INSTANCES, json!({ "name": name })).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["state"], "PROVISIONING");
    v
}

fn synced_req(instance: &str, source: &str, target: &str) -> Value {
    json!({ "database_instance": instance, "source_table": source, "target_table": target })
}

/// A table with snapshot 7 owned by `owner-<sfx>`, and an instance of the
/// owner; returns (sfx, owner, catalog, source table, owner's instance).
async fn sync_setup(srv: &Server) -> (String, String, String, String, String) {
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    commit_snapshot(srv, &job(&owner), &c, 7).await;
    let db_owner = format!("o_{sfx}");
    instance(srv, &job(&owner), &db_owner).await;
    let source = format!("{c}.s.t");
    (sfx, owner, c, source, db_owner)
}

// covers("AC-OLTP-03")
#[tokio::test]
async fn a_synced_table_needs_manage_on_the_source_and_on_the_instance() {
    let srv = Server::start().await;
    let (sfx, owner, c, source, db_owner) = sync_setup(&srv).await;
    let (bob, db_bob) = (format!("bob-{sfx}"), format!("b_{sfx}"));
    instance(&srv, &job(&bob), &db_bob).await;

    // bob may manage his instance but not the source table.
    let (s, v) = srv
        .post(&job(&bob), SYNCED, synced_req(&db_bob, &source, "t1"))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no MANAGE on the source: {v}");
    let privs = ["MANAGE", "USE CATALOG", "USE SCHEMA"];
    srv.grant(&job(&owner), ("catalog", &c), &bob, &privs).await;
    // ...and now the source, but not the owner's instance.
    let (s, v) = srv
        .post(&job(&bob), SYNCED, synced_req(&db_owner, &source, "t1"))
        .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "no CAN_MANAGE on the instance: {v}"
    );
    let (s, synced) = srv
        .post(&job(&bob), SYNCED, synced_req(&db_bob, &source, "t1"))
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{synced}");
    assert_eq!(synced["snapshot_id"], 7);
    assert_eq!(synced["target_table"], "public.t1");
    let job_path = format!("/1.0/lake/jobs/{}", synced["last_job_id"].as_str().unwrap());
    let (s, j) = srv.get(&job(&bob), &job_path).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        (j["kind"].clone(), j["run_as"].clone()),
        (json!("sync_table"), json!(bob))
    );
}

// covers("AC-OLTP-03")
#[tokio::test]
async fn a_source_with_a_row_filter_cannot_be_synced() {
    let srv = Server::start().await;
    let (_, owner, _, source, db_owner) = sync_setup(&srv).await;
    let filter = format!("/1.0/lake/tables/{source}/row-filter");
    let body = Some(json!({ "expression": "id > 1" }));
    let (s, v) = srv
        .call(&job(&owner), reqwest::Method::PUT, &filter, body)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv
        .post(&job(&owner), SYNCED, synced_req(&db_owner, &source, "t2"))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error_code"], "PERMISSION_DENIED");
    assert!(v["message"].as_str().unwrap().contains("row filter"), "{v}");
    let (s, _) = srv.delete(&job(&owner), &filter).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = srv
        .post(&job(&owner), SYNCED, synced_req(&db_owner, &source, "t2"))
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
}

#[tokio::test]
async fn instances_are_seen_only_by_their_holders_and_only_in_their_workspace() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, eve) = (format!("owner-{sfx}"), format!("eve-{sfx}"));
    let name = format!("i_{sfx}");
    let created = instance(&srv, &job(&owner), &name).await;
    assert!(created["database"].as_str().unwrap().starts_with("db_"));
    let path = format!("{INSTANCES}/{name}");
    let (s, _) = srv.get(&job(&owner), &path).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = srv.get(&job(&eve), &path).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no CAN_USE");
    let (_, list) = srv.get(&job(&eve), INSTANCES).await;
    let names: Vec<&str> = list["database_instances"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["name"].as_str())
        .collect();
    assert!(!names.contains(&name.as_str()), "{list}");

    let ws = format!("w{sfx}");
    let id = srv.workspace(&ws).await;
    srv.add_member(&id, &owner, "MEMBER").await;
    let (s, v) = srv.get(&job(&format!("{owner}@{ws}")), &path).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "another workspace's instance: {v}"
    );
    let (s, v) = srv.delete(&job(&eve), &path).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "only IS_OWNER drops: {v}");
    let (s, v) = srv.delete(&job(&owner), &path).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = srv.get(&job(&owner), &path).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

async fn acl_change(
    srv: &Server,
    token: &str,
    name: &str,
    principal: &str,
    (add, remove): (&[&str], &[&str]),
) -> (StatusCode, Value) {
    let body = json!({ "changes": [{ "principal": principal, "add": add, "remove": remove }] });
    let path = format!("{INSTANCES}/{name}/permissions");
    srv.patch(token, &path, body).await
}

fn holds(acl: &Value, principal: &str, level: &str) -> bool {
    acl["privilege_assignments"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|a| {
            a["principal"] == principal
                && a["privileges"]
                    .as_array()
                    .is_some_and(|p| p.contains(&json!(level)))
        })
}

// covers("AC-OLTP-05")
#[tokio::test]
async fn can_use_is_granted_and_revoked_and_is_owner_is_never_granted() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, bob) = (format!("owner-{sfx}"), format!("bob-{sfx}"));
    let name = format!("acl_{sfx}");
    instance(&srv, &job(&owner), &name).await;
    let path = format!("{INSTANCES}/{name}");
    let synced = format!("{SYNCED}?database_instance={name}");
    assert_eq!(srv.get(&job(&bob), &path).await.0, StatusCode::FORBIDDEN);

    let (s, acl) = acl_change(&srv, &job(&owner), &name, &bob, (&["CAN_USE"], &[])).await;
    assert_eq!(s, StatusCode::OK, "{acl}");
    assert!(
        holds(&acl, &bob, "CAN_USE") && holds(&acl, &owner, "IS_OWNER"),
        "{acl}"
    );
    assert_eq!(
        srv.get(&job(&bob), &path).await.0,
        StatusCode::OK,
        "CAN_USE reads"
    );
    assert_eq!(srv.get(&job(&bob), &synced).await.0, StatusCode::OK);
    let (s, v) = srv.get(&job(&bob), &format!("{path}/permissions")).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "the ACL needs CAN_MANAGE: {v}");
    let (s, v) = acl_change(&srv, &job(&bob), &name, &bob, (&["CAN_MANAGE"], &[])).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "CAN_USE cannot grant: {v}");

    let (s, v) = acl_change(&srv, &job(&owner), &name, &bob, (&[], &["CAN_USE"])).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!holds(&v, &bob, "CAN_USE"), "{v}");
    let (s, v) = srv.get(&job(&bob), &path).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "the next call after the revoke: {v}"
    );

    let (s, v) = acl_change(&srv, &job(&owner), &name, &bob, (&["IS_OWNER"], &[])).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error_code"], "INVALID_PARAMETER_VALUE");
    let (_, acl) = srv.get(&job(&owner), &format!("{path}/permissions")).await;
    assert!(!holds(&acl, &bob, "IS_OWNER"), "{acl}");
}

// covers("AC-OLTP-05")
#[tokio::test]
async fn a_group_grant_reaches_its_members_until_revoked() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let name = format!("grp_{sfx}");
    instance(&srv, &job(&owner), &name).await;
    let group = format!("dbusers{sfx}");
    let body = json!({ "displayName": group, "members": [{ "value": carol }] });
    let (s, v) = srv
        .post(&admin(), "/2.0/preview/scim/v2/Groups", body)
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let acl_path = format!("{INSTANCES}/{name}/permissions");
    assert_eq!(
        srv.get(&job(&carol), &acl_path).await.0,
        StatusCode::FORBIDDEN
    );

    let (s, v) = acl_change(&srv, &job(&owner), &name, &group, (&["CAN_MANAGE"], &[])).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.get(&job(&carol), &acl_path).await;
    assert_eq!(s, StatusCode::OK, "a member manages: {v}");
    assert!(holds(&v, &group, "CAN_MANAGE"), "{v}");

    let (s, v) = acl_change(&srv, &job(&owner), &name, &group, (&[], &["CAN_MANAGE"])).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let path = format!("{INSTANCES}/{name}");
    assert_eq!(srv.get(&job(&carol), &path).await.0, StatusCode::FORBIDDEN);
}
