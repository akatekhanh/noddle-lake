//! Row filters and column masks against the dev stack: who may write them,
//! what resolvePolicies answers per principal, and the storage-credential
//! rule for internal jobs and external engines.

#![cfg(test)]

mod common;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const GROUPS: &str = "/2.0/preview/scim/v2/Groups";
const RESOLVE: &str = "/1.0/lake/policies/resolve";

fn policies_path(full_name: &str) -> String {
    format!("/1.0/lake/tables/{full_name}/policies")
}

fn row_filter_path(full_name: &str) -> String {
    format!("/1.0/lake/tables/{full_name}/row-filter")
}

fn mask_path(full_name: &str, column: &str) -> String {
    format!("/1.0/lake/tables/{full_name}/column-masks/{column}")
}

fn ice_table(c: &str, t: &str) -> String {
    format!("{}/{t}", tables_path(c, "s"))
}

async fn put(srv: &Server, token: &str, path: &str, expression: &str) -> (StatusCode, Value) {
    let body = json!({ "expression": expression });
    srv.call(token, reqwest::Method::PUT, path, Some(body))
        .await
}

async fn table_id(srv: &Server, owner: &str, full_name: &str) -> String {
    let (s, v) = srv
        .get(
            &job(owner),
            &format!("/2.1/unity-catalog/tables/{full_name}"),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["table_id"].as_str().unwrap().to_string()
}

/// A data token for `who` (an external caller's token, as a browser's).
async fn data_token(srv: &Server, who: &str) -> String {
    let (s, v) = srv
        .post(&ext(who), "/1.0/lake/data-tokens", json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_string()
}

async fn resolve(srv: &Server, token: &str, table_id: &str) -> (StatusCode, Value) {
    srv.post(token, RESOLVE, json!({ "table_ids": [table_id] }))
        .await
}

/// The first table of a 200 resolve answer.
async fn resolved(srv: &Server, token: &str, table_id: &str) -> Value {
    let (s, v) = resolve(srv, token, table_id).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["tables"][0].clone()
}

async fn group(srv: &Server, name: &str, members: &[&str]) {
    let members: Vec<Value> = members.iter().map(|m| json!({ "value": m })).collect();
    let body = json!({ "displayName": name, "members": members });
    let (s, v) = srv.post(&admin(), GROUPS, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
}

/// Catalog c_<sfx>.s.t owned by `owner`; `readers` get USE and SELECT.
async fn shared_table(srv: &Server, owner: &str, sfx: &str, readers: &[&str]) -> String {
    let c = srv.catalog(owner, sfx).await;
    srv.table(&job(owner), &c, "s", "t").await;
    for r in readers {
        srv.grant(
            &job(owner),
            ("catalog", &c),
            r,
            &["USE CATALOG", "USE SCHEMA", "SELECT"],
        )
        .await;
    }
    c
}

// covers("AC-POL-04")
#[tokio::test]
async fn only_manage_holders_write_policies_and_the_next_resolve_sees_it() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, bob) = (format!("owner-{sfx}"), format!("bob-{sfx}"));
    let c = shared_table(&srv, &owner, &sfx, &[&bob]).await;
    let t = format!("{c}.s.t");
    let id = table_id(&srv, &owner, &t).await;
    let bob_token = data_token(&srv, &bob).await;
    let before = resolved(&srv, &bob_token, &id).await;
    assert_eq!(before["select"], json!(true));
    assert_eq!(before["row_filter"], Value::Null);

    let (s, v) = put(&srv, &job(&bob), &row_filter_path(&t), "v = 'x'").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "SELECT is not MANAGE: {v}");
    let (s, v) = put(&srv, &ext(&owner), &row_filter_path(&t), "v = 'x'").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["row_filter"]["expression"], json!("v = 'x'"));
    let filter = resolved(&srv, &bob_token, &id).await["row_filter"].clone();
    assert_eq!(
        filter,
        json!({"op": "compare", "cmp": "=", "left": {"op": "column", "name": "v"},
               "right": {"op": "string", "value": "x"}})
    );

    let mask = "CASE WHEN current_user() = 'nobody' THEN v ELSE '***' END";
    let (s, v) = put(&srv, &job(&bob), &mask_path(&t, "v"), mask).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let (s, v) = put(&srv, &job(&owner), &mask_path(&t, "v"), mask).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let masks = resolved(&srv, &bob_token, &id).await["column_masks"].clone();
    assert_eq!(masks, json!({"v": {"op": "string", "value": "***"}}));
    let (s, v) = srv.get(&job(&owner), &policies_path(&t)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["column_masks"][0]["column"], json!("v"));

    let (s, _) = srv.delete(&job(&bob), &row_filter_path(&t)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = srv.delete(&job(&owner), &row_filter_path(&t)).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = srv.delete(&job(&owner), &mask_path(&t, "v")).await;
    assert_eq!(s, StatusCode::OK);
    let after = resolved(&srv, &bob_token, &id).await;
    assert_eq!(after["row_filter"], Value::Null);
    assert_eq!(after["column_masks"], json!({}));
}

#[tokio::test]
async fn policies_outside_the_expression_language_are_refused() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let c = shared_table(&srv, &owner, &sfx, &[]).await;
    let t = format!("{c}.s.t");
    for bad in [
        "id IN (SELECT id FROM other)",
        "other = 1",
        "upper(v) = 'X'",
        "v = 1",
        "v",
    ] {
        let (s, v) = put(&srv, &job(&owner), &row_filter_path(&t), bad).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
        assert_eq!(v["error_code"], json!("INVALID_PARAMETER_VALUE"), "{bad}");
    }
    let (s, v) = put(&srv, &job(&owner), &mask_path(&t, "id"), "'hidden'").await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "a mask keeps the column type: {v}"
    );
    let (s, v) = put(&srv, &job(&owner), &mask_path(&t, "nope"), "NULL").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
}

#[tokio::test]
async fn resolve_takes_data_tokens_only_and_answers_select() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, eve) = (format!("owner-{sfx}"), format!("eve-{sfx}"));
    let c = shared_table(&srv, &owner, &sfx, &[]).await;
    let id = table_id(&srv, &owner, &format!("{c}.s.t")).await;
    let (s, _) = resolve(&srv, &ext(&eve), &id).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "platform tokens are refused");
    let token = data_token(&srv, &eve).await;
    let (s, _) = srv.get(&token, "/2.1/unity-catalog/catalogs").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "data tokens work nowhere else");
    let answer = resolved(&srv, &token, &id).await;
    assert_eq!(answer["select"], json!(false), "{answer}");
    let (s, _) = srv.post(&token, RESOLVE, json!({ "table_ids": [] })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

// covers("AC-POL-03")
#[tokio::test]
async fn internal_jobs_get_credentials_only_when_every_policy_is_inert() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol, auditors) = (
        format!("owner-{sfx}"),
        format!("carol-{sfx}"),
        format!("auditors-{sfx}"),
    );
    let c = shared_table(&srv, &owner, &sfx, &[&carol]).await;
    let t = format!("{c}.s.t");
    let id = table_id(&srv, &owner, &t).await;
    let filter = format!("is_account_group_member('{auditors}') OR v = 'eu'");
    let (s, v) = put(&srv, &job(&owner), &row_filter_path(&t), &filter).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let read = json!({ "table_id": id, "operation": "READ" });
    let creds = "/2.1/unity-catalog/temporary-table-credentials";

    for who in [&carol, &owner] {
        let (s, v) = srv.get(&job(who), &ice_table(&c, "t")).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{who}: the filter applies: {v}");
        let (s, _) = srv.post(&job(who), creds, read.clone()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{who}: no role is exempt");
    }
    group(&srv, &auditors, &[&carol]).await;
    let (s, v) = srv.get(&job(&carol), &ice_table(&c, "t")).await;
    assert_eq!(s, StatusCode::OK, "inert for a member: {v}");
    assert!(v["config"]["s3.session-token"].is_string());
    let (s, v) = srv.post(&job(&carol), creds, read).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

// covers("AC-CRED-02")
#[tokio::test]
async fn external_engines_never_get_credentials_for_a_table_with_a_policy() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, dave, everyone) = (
        format!("owner-{sfx}"),
        format!("dave-{sfx}"),
        format!("everyone-{sfx}"),
    );
    let c = shared_table(&srv, &owner, &sfx, &[&dave]).await;
    for who in [&owner, &dave] {
        srv.grant(
            &job(&owner),
            ("schema", &format!("{c}.s")),
            who,
            &["EXTERNAL USE SCHEMA"],
        )
        .await;
    }
    let t = format!("{c}.s.t");
    let id = table_id(&srv, &owner, &t).await;
    let read = json!({ "table_id": id, "operation": "READ" });
    let creds = "/2.1/unity-catalog/temporary-table-credentials";
    for who in [&owner, &dave] {
        let (s, v) = srv.post(&ext(who), creds, read.clone()).await;
        assert_eq!(s, StatusCode::OK, "{who}: no policy yet: {v}");
    }
    // A mask that is inert for both of them still closes the external path.
    group(&srv, &everyone, &[&owner, &dave]).await;
    let mask = format!("CASE WHEN is_account_group_member('{everyone}') THEN v ELSE NULL END");
    let (s, v) = put(&srv, &job(&owner), &mask_path(&t, "v"), &mask).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    for who in [&owner, &dave] {
        let (s, v) = srv.post(&ext(who), creds, read.clone()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{who}: {v}");
        assert_eq!(v["error_code"], json!("PERMISSION_DENIED"));
        let (s, _) = srv.get(&ext(who), &ice_table(&c, "t")).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{who}: Iceberg load");
        let (s, _) = srv.post(&job(who), creds, read.clone()).await;
        assert_eq!(s, StatusCode::OK, "{who}: an internal job, inert mask");
    }
}
