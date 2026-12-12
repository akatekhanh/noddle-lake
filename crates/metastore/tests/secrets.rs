//! Data-plane secrets against the real stack (P-BOUNDARY-01): connection
//! options refuse secret names; putConnectionSecrets' channel half records
//! option names for a MANAGE holder; deleting a secret scope or a
//! connection leaves a tombstone (migration 0021's triggers) that the
//! gateway's sweep reads with its service token only.

#![cfg(test)]

mod common;

use chrono::Utc;
use common::*;
use lake_metastore::adapters::tokens::sign;
use lake_metastore::domain::gateway::GatewayClaims;
use reqwest::StatusCode;
use serde_json::{Value, json};

const CHANNEL: &str = "/internal/gateway/v1";
const SERVICE_HEADER: &str = "x-lake-gateway-token";
const CONNECTIONS: &str = "/2.1/unity-catalog/connections";

fn service_token(srv: &Server) -> String {
    let key = srv.var("LAKE_DATA_TOKEN_KEY");
    sign(
        key.as_bytes(),
        &GatewayClaims::new(Utc::now().timestamp() + 60),
    )
    .unwrap()
}

async fn channel(
    srv: &Server,
    path: &str,
    (service, bearer): (Option<&str>, Option<&str>),
    body: Value,
) -> (StatusCode, Value) {
    let root = srv.base.trim_end_matches("/api");
    let mut req = reqwest::Client::new()
        .post(format!("{root}{CHANNEL}/{path}"))
        .json(&body);
    if let Some(s) = service {
        req = req.header(SERVICE_HEADER, s);
    }
    if let Some(b) = bearer {
        req = req.bearer_auth(b);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status();
    (status, resp.json().await.unwrap_or(Value::Null))
}

async fn data_token(srv: &Server, who: &str) -> String {
    let (s, v) = srv
        .post(&ext(who), "/1.0/lake/data-tokens", json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_string()
}

/// Every tombstone after `after`, page by page.
async fn tombstones(srv: &Server, after: i64) -> Vec<Value> {
    let service = service_token(srv);
    let (mut cursor, mut out) = (after, vec![]);
    loop {
        let body = json!({ "after": cursor });
        let (s, v) = channel(srv, "deleted-secrets", (Some(&service), None), body).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let page = v["deletions"].as_array().unwrap().clone();
        let Some(last) = page.last() else {
            return out;
        };
        cursor = last["seq"].as_i64().unwrap();
        out.extend(page);
    }
}

async fn create_connection(srv: &Server, name: &str, options: Value) -> (StatusCode, Value) {
    let body = json!({ "name": name, "connection_type": "OPENAI_COMPATIBLE", "options": options });
    srv.post(&admin(), CONNECTIONS, body).await
}

#[tokio::test]
async fn connection_options_refuse_secret_names_in_any_case() {
    let srv = Server::start().await;
    let name = format!("conn_{}", unique());
    for secret in ["API_KEY", "Password", "client_secret", "db_token"] {
        let mut options = json!({ "base_url": "http://p.invalid/v1" });
        options[secret] = json!("x");
        let (s, v) = create_connection(&srv, &name, options).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{secret}: {v}");
        assert_eq!(v["error_code"], "INVALID_PARAMETER_VALUE", "{v}");
    }
    let base = json!({ "base_url": "http://p.invalid/v1" });
    let (s, v) = create_connection(&srv, &name, base).await;
    assert!(s.is_success(), "{v}");
    let path = format!("{CONNECTIONS}/{name}");
    let update = json!({ "options": { "Secret": "x" } });
    let (s, v) = srv.patch(&admin(), &path, update).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error_code"], "INVALID_PARAMETER_VALUE", "{v}");
    let (s, _) = srv.delete(&admin(), &path).await;
    assert!(s.is_success());
}

/// `name` as listConnections shows it (paging through every page).
async fn listed_connection(srv: &Server, name: &str) -> Value {
    let mut token = String::new();
    loop {
        let path = format!("{CONNECTIONS}?max_results=100&page_token={token}");
        let (s, page) = srv.get(&admin(), &path).await;
        assert_eq!(s, StatusCode::OK, "{page}");
        let items = page["connections"].as_array().cloned().unwrap_or_default();
        if let Some(c) = items.into_iter().find(|c| c["name"] == name) {
            return c;
        }
        match page["next_page_token"].as_str() {
            Some(next) if !next.is_empty() => token = next.to_string(),
            _ => panic!("{name} is not listed"),
        }
    }
}

/// Connection.secret_options after the put: the names, per data plane,
/// never a value; getConnection and listConnections agree.
async fn shows_secret_names(srv: &Server, name: &str) {
    // Connection.secret_options: the names, per data plane, never a value.
    let (s, conn) = srv.get(&admin(), &format!("{CONNECTIONS}/{name}")).await;
    assert_eq!(s, StatusCode::OK, "{conn}");
    let shown = conn["secret_options"].as_array().unwrap();
    assert_eq!(shown.len(), 1, "{conn}");
    assert_eq!(shown[0]["names"], json!(["api_key"]), "{conn}");
    assert_eq!(shown[0]["updated_at"], 42, "{conn}");
    assert!(shown[0]["data_plane_id"].is_string(), "{conn}");
    let listed = listed_connection(srv, name).await;
    assert_eq!(listed["secret_options"], conn["secret_options"]);
}

#[tokio::test]
async fn the_channel_records_connection_secret_names_and_the_sweep_sees_deletions() {
    let srv = Server::start().await;
    let sfx = unique();
    let start = tombstones(&srv, 0).await;
    let cursor = start.last().map_or(0, |t| t["seq"].as_i64().unwrap());
    let name = format!("conn_{sfx}");
    let (s, v) = create_connection(&srv, &name, json!({ "base_url": "http://p.invalid" })).await;
    assert!(s.is_success(), "{v}");
    let (token, service) = (data_token(&srv, ADMIN).await, service_token(&srv));
    let body = json!({ "name": name, "keys": ["api_key"], "updated_at": 42 });
    let (s, _) = channel(
        &srv,
        "connection-secret-options",
        (None, Some(&token)),
        body.clone(),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "no service token");
    let both = (Some(service.as_str()), Some(token.as_str()));
    let (s, v) = channel(&srv, "connection-secret-options", both, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let id = v["connection_id"].as_str().unwrap().to_string();
    shows_secret_names(&srv, &name).await;
    let mut valued = body.clone();
    valued["values"] = json!({ "api_key": "sk-1" });
    let (s, _) = channel(&srv, "connection-secret-options", both, valued).await;
    assert!(s.is_client_error(), "a value is never accepted: {s}");
    let stranger = data_token(&srv, &format!("stranger-{sfx}")).await;
    let theirs = (Some(service.as_str()), Some(stranger.as_str()));
    let (s, _) = channel(&srv, "connection-secret-options", theirs, body).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "MANAGE is checked");

    let owner = format!("owner-{sfx}");
    let scope = json!({ "name": format!("scope-{sfx}") });
    let (s, scope) = srv
        .post(&ext(&owner), "/1.0/lake/secret-scopes", scope)
        .await;
    assert_eq!(s, StatusCode::CREATED, "{scope}");
    let scope_id = scope["id"].as_str().unwrap().to_string();
    let path = format!("/1.0/lake/secret-scopes/{scope_id}");
    let (s, v) = srv.delete(&ext(&owner), &path).await;
    assert!(s.is_success(), "{v}");
    let (s, v) = srv.delete(&admin(), &format!("{CONNECTIONS}/{name}")).await;
    assert!(s.is_success(), "{v}");

    let (s, _) = channel(&srv, "deleted-secrets", (None, None), json!({})).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "service token only");
    let names: Vec<String> = tombstones(&srv, cursor)
        .await
        .iter()
        .map(|t| t["namespace"].as_str().unwrap().to_string())
        .collect();
    assert!(names.contains(&format!("scope-{scope_id}")), "{names:?}");
    assert!(names.contains(&format!("connection-{id}")), "{names:?}");
}
