//! Serving control: marts pinned to snapshots and data tokens.

#![cfg(test)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use common::*;
use hmac::{Hmac, Mac};
use lake_kernel::domain::{Principal, Tenant};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sha2::Sha256;

const MARTS: &str = "/1.0/lake/serving/marts";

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

/// Every mart name `token` may see, following pages: a page may be empty
/// with a continuation token once the shared dev database holds many marts.
async fn visible_marts(srv: &Server, token: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut path = MARTS.to_string();
    loop {
        let (_, v) = srv.get(token, &path).await;
        names.extend(mart_names(&v));
        let Some(next) = v["next_page_token"].as_str() else {
            return names;
        };
        path = format!("{MARTS}?page_token={next}");
    }
}

fn mart_names(v: &Value) -> Vec<String> {
    v["marts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["name"].as_str().map(String::from))
        .collect()
}

// covers("AC-SERVE-02")
#[tokio::test]
async fn marts_are_pinned_to_a_snapshot_and_copied_by_a_job() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, bob) = (format!("owner-{sfx}"), format!("bob-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    let source = format!("{c}.s.t");
    let req = json!({ "name": format!("m{sfx}"), "source_table": source });
    let (s, v) = srv.post(&job(&owner), MARTS, req.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no snapshot yet: {v}");

    commit_snapshot(&srv, &job(&owner), &c, 7).await;
    let (s, v) = srv.post(&job(&bob), MARTS, req.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "needs MANAGE on the table: {v}");
    let (s, mart) = srv.post(&job(&owner), MARTS, req).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{mart}");
    assert_eq!(mart["snapshot_id"], 7);
    assert_eq!(mart["served_snapshot_id"], Value::Null);
    let db = format!("ws_{}", Tenant::dev().workspace_id.simple());
    assert_eq!(mart["target_database"], db.as_str());
    let (s, j) = srv
        .get(
            &job(&owner),
            &format!("/1.0/lake/jobs/{}", mart["last_job_id"].as_str().unwrap()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        (j["kind"].clone(), j["status"].clone()),
        (json!("serve_copy"), json!("pending"))
    );

    commit_snapshot(&srv, &job(&owner), &c, 8).await;
    let id = mart["id"].as_str().unwrap();
    let (s, again) = srv
        .post(&job(&owner), &format!("{MARTS}/{id}/refresh"), json!({}))
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{again}");
    assert_eq!(
        again["snapshot_id"], 8,
        "a refresh re-pins to the current snapshot"
    );
    assert_ne!(again["last_job_id"], mart["last_job_id"]);

    let names = visible_marts(&srv, &job(&bob)).await;
    assert!(
        !names.contains(&format!("m{sfx}")),
        "no SELECT on the source"
    );
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &bob,
        &["USE CATALOG", "USE SCHEMA", "SELECT"],
    )
    .await;
    let names = visible_marts(&srv, &job(&bob)).await;
    assert!(names.contains(&format!("m{sfx}")), "{names:?}");
}

fn verify(key: &str, token: &str) -> Value {
    let (body, sig) = token.split_once('.').unwrap();
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    mac.verify_slice(&URL_SAFE_NO_PAD.decode(sig).unwrap())
        .expect("signature");
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap()
}

#[tokio::test]
async fn data_tokens_bind_the_caller_and_workspace_for_at_most_fifteen_minutes() {
    let srv = Server::start().await;
    let bob = format!("bob-{}", unique());
    let (s, v) = srv
        .post(&ext(&bob), "/1.0/lake/data-tokens", json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["gateway_url"], GATEWAY_URL);
    let claims = verify(
        &srv.var("LAKE_DATA_TOKEN_KEY"),
        v["token"].as_str().unwrap(),
    );
    let dev = Tenant::dev();
    assert_eq!(
        claims["sub"],
        Principal::new(bob.as_str(), dev, true).id().to_string()
    );
    assert_eq!(claims["ws"], dev.workspace_id.to_string());
    let left = claims["exp"].as_i64().unwrap() - Utc::now().timestamp();
    assert!((890..=900).contains(&left), "{left}");
    assert_eq!(
        (claims["typ"].as_str(), claims["aud"].as_str()),
        (Some("data"), Some("lake-query-gateway"))
    );
    // Phase 5 (ADR-024): the account and its authorization store too.
    assert_eq!(claims.as_object().unwrap().len(), 7);
    assert_eq!(claims["acc"], dev.account_id.to_string());
    assert!(claims["fga_store"].as_str().is_some_and(|s| !s.is_empty()));
    let (s, _) = srv
        .post(
            &ext(&bob),
            "/1.0/lake/data-tokens",
            json!({ "ttl_seconds": 901 }),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
