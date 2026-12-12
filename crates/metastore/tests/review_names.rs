//! Security review 2026-12-11, findings 4, 5 and 9, against the real stack:
//! principal names that cannot be OpenFGA ids are refused before anything
//! commits, a poisoned outbox batch is dead-lettered without blocking the
//! batches after it, a revoke deletes the stored subject's tuple even after
//! a same-name group appears, and the permissions endpoints answer
//! NOT_FOUND for a securable the caller cannot see.

#![cfg(test)]

mod common;

use std::time::Duration;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

const GROUPS: &str = "/2.0/preview/scim/v2/Groups";

fn perms(securable: &str, name: &str) -> String {
    format!("/2.1/unity-catalog/permissions/{securable}/{name}")
}

fn effective(securable: &str, name: &str) -> String {
    format!("/2.1/unity-catalog/effective-permissions/{securable}/{name}")
}

fn principals(v: &Value) -> Vec<String> {
    v["privilege_assignments"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["principal"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

async fn db(srv: &Server) -> PgConnection {
    PgConnection::connect(&srv.env.database_url).await.unwrap()
}

#[tokio::test]
async fn submit_job_refuses_every_internal_kind() {
    let srv = Server::start().await;
    let who = format!("mallory-{}", unique());
    for kind in ["serve_copy", "sync_table", "change_feed", "oltp_provision"] {
        let payload =
            json!({ "instance_id": Uuid::new_v4().to_string(), "database": "db_x", "drop": true });
        let body = json!({ "kind": kind, "payload": payload });
        let (s, v) = srv.post(&job(&who), "/1.0/lake/jobs", body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{kind}: {v}");
        assert_eq!(v["error_code"], "INVALID_PARAMETER_VALUE", "{v}");
    }
}

#[tokio::test]
async fn names_that_cannot_be_tuple_ids_are_refused_before_anything_commits() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let c = srv.catalog(&owner, &sfx).await;
    for bad in ["a b", "*", "user:x", "eng#member"] {
        let (s, v) = srv
            .change(&job(&owner), ("catalog", &c), bad, (&["USE CATALOG"], &[]))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
        let body = json!({ "displayName": bad });
        let (s, v) = srv.post(&admin(), GROUPS, body).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "group {bad}: {v}");
    }
    let ws = srv.workspace(&format!("rv{sfx}")).await;
    let body = json!({ "changes": [{ "principal": "a:b", "add": ["MEMBER"] }] });
    let (s, v) = srv
        .patch(
            &admin(),
            &format!("/1.0/lake/workspaces/{ws}/members"),
            body,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) = srv.get(&job(&owner), &perms("catalog", &c)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(principals(&v).is_empty(), "nothing committed: {v}");
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &format!("ann.{sfx}@example.com"),
        &["USE CATALOG"],
    )
    .await;
}

#[tokio::test]
async fn permissions_of_a_catalog_the_caller_cannot_see_are_not_found() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, zed) = (format!("owner-{sfx}"), format!("zed-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    let (s, v) = srv.get(&ext(&zed), &perms("catalog", &c)).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let (s, v) = srv.get(&ext(&zed), &effective("catalog", &c)).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let missing = format!("nope_{sfx}");
    let (s_missing, _) = srv.get(&ext(&zed), &perms("catalog", &missing)).await;
    assert_eq!(
        s_missing,
        StatusCode::NOT_FOUND,
        "the same answer as a missing one"
    );
    srv.grant(&job(&owner), ("catalog", &c), &zed, &["USE CATALOG"])
        .await;
    let (s, v) = srv.get(&ext(&zed), &perms("catalog", &c)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(principals(&v), vec![zed.clone()], "only its own: {v}");
    let (s, v) = srv.get(&ext(&zed), &effective("catalog", &c)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn a_revoke_deletes_the_users_tuple_after_a_same_name_group_appears() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, u) = (format!("owner-{sfx}"), format!("u-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.grant(&job(&owner), ("catalog", &c), &u, &["USE CATALOG"])
        .await;
    let (s, v) = srv.get(&ext(&u), &effective("catalog", &c)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // The API refuses a group named like a user holding grants...
    let (s, v) = srv
        .post(&admin(), GROUPS, json!({ "displayName": u }))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    // ...but a directory sync could still leave one behind.
    let mut conn = db(&srv).await;
    let group = Uuid::new_v4();
    sqlx::query("INSERT INTO groups (id, account_id, display_name) VALUES ($1, $2, $3)")
        .bind(group)
        .bind(lake_kernel::domain::Tenant::dev().account_id)
        .bind(&u)
        .execute(&mut conn)
        .await
        .unwrap();
    let (s, v) = srv
        .change(&job(&owner), ("catalog", &c), &u, (&[], &["USE CATALOG"]))
        .await;
    sqlx::query("DELETE FROM groups WHERE id = $1")
        .bind(group)
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.get(&ext(&u), &effective("catalog", &c)).await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "the user's own tuple is gone: {v}"
    );
}

/// Outbox rows of `account` with their (applied, dead) flags, in id order.
async fn outbox_state(conn: &mut PgConnection, account: Uuid) -> Vec<(bool, bool)> {
    sqlx::query_as(
        "SELECT applied_at IS NOT NULL, dead_at IS NOT NULL FROM fga_outbox WHERE account_id = $1 ORDER BY id",
    )
    .bind(account)
    .fetch_all(conn)
    .await
    .unwrap()
}

async fn enqueue(conn: &mut PgConnection, account: Uuid, (op, user, object): (&str, &str, &str)) {
    sqlx::query(
        "INSERT INTO fga_outbox (account_id, batch_id, op, fga_user, relation, object) VALUES ($1, $2, $3, $4, 'owner', $5)",
    )
    .bind(account)
    .bind(Uuid::new_v4())
    .bind(op)
    .bind(user)
    .bind(object)
    .execute(conn)
    .await
    .unwrap();
}

/// A new OpenFGA store with the model, for one test account.
async fn own_store(srv: &Server) -> String {
    let base = srv
        .env
        .vars
        .iter()
        .find(|(k, _)| k == "LAKE_OPENFGA_URL")
        .map(|(_, v)| v.trim_end_matches('/').to_string())
        .unwrap();
    let created: Value = srv
        .http
        .post(format!("{base}/stores"))
        .json(&json!({ "name": format!("review-outbox-{}", unique()) }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let store = created["id"].as_str().unwrap().to_string();
    let model: Value = serde_json::from_str(lake_metastore::adapters::openfga::MODEL_JSON).unwrap();
    let written = srv
        .http
        .post(format!("{base}/stores/{store}/authorization-models"))
        .json(&model)
        .send()
        .await
        .unwrap();
    assert!(written.status().is_success(), "{}", written.status());
    store
}

#[tokio::test]
async fn a_poisoned_outbox_batch_is_dead_lettered_and_later_batches_apply() {
    let srv = Server::start().await;
    let mut conn = db(&srv).await;
    // A fresh account with its own authorization store (ADR-024; an
    // account never shares a store, ADR-039), so the shared dev account's
    // queue and store are never involved.
    let account = Uuid::new_v4();
    let store = own_store(&srv).await;
    sqlx::query("INSERT INTO accounts (id, name, fga_store) VALUES ($1, $2, $3)")
        .bind(account)
        .bind(format!("review-outbox-{}", unique()))
        .bind(&store)
        .execute(&mut conn)
        .await
        .unwrap();
    let object = format!("catalog:{}", Uuid::new_v4());
    let user = format!("user:{}", Uuid::new_v4());
    enqueue(&mut conn, account, ("write", "user:a b", &object)).await;
    enqueue(&mut conn, account, ("write", &user, &object)).await;
    enqueue(&mut conn, account, ("delete", &user, &object)).await;
    let mut state = Vec::new();
    for _ in 0..100 {
        state = outbox_state(&mut conn, account).await;
        if state.iter().all(|(applied, _)| *applied) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        state,
        vec![(true, true), (true, false), (true, false)],
        "the refused batch is dead-lettered; the write and delete after it apply"
    );
}
