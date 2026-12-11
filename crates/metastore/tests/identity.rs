//! SCIM groups and directory-sourced membership (AC-PERM-09) against the dev stack.

#![cfg(test)]

mod common;

use chrono::Utc;
use common::*;
use lake_metastore::adapters::tokens::sign;
use lake_metastore::domain::Tenant;
use reqwest::StatusCode;
use serde_json::json;

const GROUPS: &str = "/2.0/preview/scim/v2/Groups";
const ERROR_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:Error";

/// A `job:` token for `who` that also claims group membership.
fn job_token_claiming(srv: &Server, who: &str, group: &str) -> String {
    let dev = Tenant::dev();
    let claims = json!({
        "typ": "job",
        "aud": "lake-metastore",
        "sub": who,
        "acc": dev.account_id,
        "ws": dev.workspace_id,
        "job": uuid::Uuid::new_v4(),
        "exp": Utc::now().timestamp() + 300,
        "groups": [group],
    });
    let token = sign(srv.var("LAKE_TOKEN_KEY").as_bytes(), &claims).unwrap();
    format!("job:{token}")
}

// covers("AC-PERM-09")
#[tokio::test]
async fn group_membership_comes_from_the_directory_not_from_tokens() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, dave, group) = (
        format!("owner-{sfx}"),
        format!("dave-{sfx}"),
        format!("g{sfx}"),
    );
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    let (s, v) = srv
        .post(&admin(), GROUPS, json!({ "displayName": group }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &group,
        &["USE CATALOG", "USE SCHEMA", "SELECT"],
    )
    .await;
    let t = format!("/2.1/unity-catalog/tables/{c}.s.t");

    let claiming = job_token_claiming(&srv, &dave, &group);
    let (s, v) = srv.get(&claiming, &t).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "a group claim in the token changes nothing: {v}"
    );

    let add = json!({ "schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
        "Operations": [{ "op": "add", "path": "members", "value": [{ "value": dave }] }] });
    let (s, v) = srv.patch(&admin(), &format!("{GROUPS}/{id}"), add).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        srv.get(&claiming, &t).await.0,
        StatusCode::OK,
        "directory membership counts"
    );
    assert_eq!(srv.get(&job(&dave), &t).await.0, StatusCode::OK);

    let remove = json!({ "Operations": [{ "op": "remove", "path": format!("members[value eq \"{dave}\"]") }] });
    let (s, v) = srv.patch(&admin(), &format!("{GROUPS}/{id}"), remove).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        srv.get(&job(&dave), &t).await.0,
        StatusCode::FORBIDDEN,
        "revoked on the next request"
    );
    assert_eq!(srv.get(&claiming, &t).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn groups_speak_scim() {
    let srv = Server::start().await;
    let sfx = unique();
    let group = format!("g{sfx}");
    let body = json!({ "displayName": group, "members": [{ "value": "alice" }] });
    let (s, v) = srv.post(&admin(), GROUPS, body.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(
        v["schemas"][0],
        "urn:ietf:params:scim:schemas:core:2.0:Group"
    );
    assert_eq!(v["members"][0]["value"], "alice");
    let id = v["id"].as_str().unwrap().to_string();

    let (s, v) = srv.post(&admin(), GROUPS, body).await;
    assert_eq!(
        (s, v["scimType"].clone()),
        (StatusCode::CONFLICT, json!("uniqueness")),
        "{v}"
    );
    let (s, v) = srv
        .post(
            &job(&format!("bob-{sfx}")),
            GROUPS,
            json!({ "displayName": format!("h{sfx}") }),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["schemas"][0], ERROR_SCHEMA);
    assert_eq!(v["status"], "403");

    let filter = format!("{GROUPS}?filter=displayName%20eq%20%22{group}%22");
    let (s, v) = srv.get(&job("anyone"), &filter).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["totalResults"], 1);
    assert_eq!(v["Resources"][0]["id"], id.as_str());

    let rename = json!({ "Operations": [{ "op": "replace", "value": { "displayName": format!("{group}x") } }] });
    let (s, v) = srv.patch(&admin(), &format!("{GROUPS}/{id}"), rename).await;
    assert_eq!(
        (s, v["displayName"].clone()),
        (StatusCode::OK, json!(format!("{group}x")))
    );
    let (s, _) = srv.delete(&admin(), &format!("{GROUPS}/{id}")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, v) = srv.get(&admin(), &format!("{GROUPS}/{id}")).await;
    assert_eq!(
        (s, v["schemas"][0].clone()),
        (StatusCode::NOT_FOUND, json!(ERROR_SCHEMA))
    );
}
