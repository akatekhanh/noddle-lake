//! Phase 8 against the real stack: the query gateway's channel (service
//! token, warehouse sessions, M1 history reports), listQueryHistory's
//! visibility, and the daily-use operations of database instances.

#![cfg(test)]

mod common;

use chrono::Utc;
use common::*;
use lake_kernel::domain::Tenant;
use lake_metastore::adapters::tokens::sign;
use lake_metastore::domain::gateway::GatewayClaims;
use reqwest::StatusCode;
use serde_json::{Value, json};

const CHANNEL: &str = "/internal/gateway/v1";
const SERVICE_HEADER: &str = "x-lake-gateway-token";

fn service_token(srv: &Server) -> String {
    let key = srv.var("LAKE_DATA_TOKEN_KEY");
    sign(
        key.as_bytes(),
        &GatewayClaims::new(Utc::now().timestamp() + 60),
    )
    .unwrap()
}

/// POST to the gateway channel with an optional service token and bearer.
async fn channel(
    srv: &Server,
    path: &str,
    service: Option<&str>,
    bearer: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let root = srv.base.trim_end_matches("/api");
    let url = format!("{root}{CHANNEL}/{path}");
    let mut req = reqwest::Client::new().post(url).json(&body);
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

fn entry(statement: &str, principal: &str, compute: &str) -> Value {
    json!({
        "statement_id": statement,
        "workspace_id": Tenant::dev().workspace_id.to_string(),
        "principal": principal,
        "compute_id": compute,
        "compute_name": "wh",
        "source": "sql_editor",
        "statement_kind": "SELECT",
        "tables": ["c.s.t"],
        "status": "succeeded",
        "started_at": Utc::now().timestamp_millis(),
        "duration_ms": 4,
        "rows": 1
    })
}

/// The warehouse-session call takes the service token and a data token.
async fn opens_a_session(srv: &Server, owner: &str, compute: &str, statement: &str) {
    let token = data_token(srv, owner).await;
    let service = service_token(srv);
    let body = json!({ "warehouse_id": compute, "statement_id": statement });
    let (s, _) = channel(srv, "warehouse-session", None, Some(&token), body.clone()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "no service token");
    let (s, _) = channel(
        srv,
        "warehouse-session",
        Some(&token),
        Some(&token),
        body.clone(),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNAUTHORIZED,
        "a data token is not a service token"
    );
    let (s, v) = channel(srv, "warehouse-session", Some(&service), Some(&token), body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["principal"], owner);
    assert!(v["catalog_token"].as_str().unwrap().starts_with("job:"));
}

/// M1 entries are recorded; an entry carrying statement text is refused.
async fn reports_m1_history(srv: &Server, owner: &str, compute: &str, statement: &str) {
    let service = service_token(srv);
    let report = entry(statement, owner, compute);
    let entries = json!({ "entries": [report] });
    let (s, v) = channel(srv, "query-history", Some(&service), None, entries).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let mut text = entry(&uuid::Uuid::new_v4().to_string(), owner, compute);
    text["statement_kind"] = "SELECT * FROM secrets".into();
    let entries = json!({ "entries": [text] });
    let (s, _) = channel(srv, "query-history", Some(&service), None, entries).await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "M1 only: never a statement's text"
    );
}

// covers("AC-INS-01")
#[tokio::test]
async fn the_gateway_channel_opens_sessions_and_reports_m1_history() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let wh = json!({ "name": format!("wh-{sfx}"), "engine": "duckdb", "kind": "sql_warehouse" });
    let (s, v) = srv.post(&ext(&owner), "/1.0/lake/computes", wh).await;
    assert!(s.is_success(), "{v}");
    let compute = v["compute"]["id"]
        .as_str()
        .or(v["id"].as_str())
        .unwrap()
        .to_string();
    let statement = uuid::Uuid::new_v4().to_string();
    opens_a_session(&srv, &owner, &compute, &statement).await;
    reports_m1_history(&srv, &owner, &compute, &statement).await;

    let path = format!("/1.0/lake/query-history?compute_id={compute}");
    let (s, mine) = srv.get(&ext(&owner), &path).await;
    assert_eq!(s, StatusCode::OK, "{mine}");
    let ids: Vec<&str> = mine["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["statement_id"].as_str())
        .collect();
    assert!(ids.contains(&statement.as_str()), "{mine}");
    let (s, theirs) = srv.get(&ext(&format!("bob-{sfx}")), &path).await;
    assert_eq!(s, StatusCode::OK, "{theirs}");
    assert_eq!(
        theirs["entries"],
        json!([]),
        "bob has no CAN_MONITOR on the warehouse"
    );
}

#[tokio::test]
async fn instance_state_and_backups_need_an_available_instance() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, name) = (format!("owner-{sfx}"), format!("d_{sfx}"));
    let (s, v) = srv
        .post(
            &job(&owner),
            "/1.0/lake/database-instances",
            json!({ "name": name }),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert_eq!(
        (v["capacity"].as_str(), v["backup_retention_days"].as_i64()),
        (Some("CU_1"), Some(7))
    );
    let base = format!("/1.0/lake/database-instances/{name}");

    let (s, v) = srv
        .post(
            &job(&owner),
            &format!("{base}/state"),
            json!({ "state": "stopped" }),
        )
        .await;
    assert_eq!(
        (s, v["error_code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("FAILED_PRECONDITION")),
        "{v}"
    );
    let (s, v) = srv
        .post(
            &job(&owner),
            &format!("{base}/state"),
            json!({ "state": "running", "capacity": "CU_3" }),
        )
        .await;
    assert_eq!(v["error_code"], "INVALID_PARAMETER_VALUE", "{s} {v}");
    let (s, v) = srv
        .post(&job(&owner), &format!("{base}/backups"), json!({}))
        .await;
    assert_eq!(v["error_code"], "FAILED_PRECONDITION", "{s} {v}");
    let (s, v) = srv.get(&job(&owner), &format!("{base}/backups")).await;
    assert_eq!((s, &v["backups"]), (StatusCode::OK, &json!([])), "{v}");
    let (s, v) = srv
        .get(&job(&format!("bob-{sfx}")), &format!("{base}/backups"))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no CAN_USE: {v}");
}

/// putSecret's control-plane half: the gateway reports a key name and time
/// (never a value) for a WRITE holder; listSecrets shows it.
#[tokio::test]
async fn the_gateway_channel_records_secret_keys_never_values() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let (s, scope) = srv
        .post(
            &ext(&owner),
            "/1.0/lake/secret-scopes",
            json!({ "name": format!("scope-{sfx}") }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{scope}");
    let id = scope["id"].as_str().unwrap().to_string();
    let token = data_token(&srv, &owner).await;
    let service = service_token(&srv);
    let put = json!({ "scope_id": id, "key": "api_key", "updated_at": 42 });
    let (s, _) = channel(&srv, "secret-key", None, Some(&token), put.clone()).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "no service token");
    let (s, v) = channel(&srv, "secret-key", Some(&service), Some(&token), put).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let path = format!("/1.0/lake/secret-scopes/{id}/secrets");
    let (s, v) = srv.get(&ext(&owner), &path).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["secrets"],
        json!([{ "key": "api_key", "updated_at": 42 }])
    );
    let value = json!({ "scope_id": id, "key": "k", "updated_at": 1, "value": "sk-1" });
    let (s, _) = channel(&srv, "secret-key", Some(&service), Some(&token), value).await;
    assert!(s.is_client_error(), "a value is never accepted: {s}");
    let stranger = data_token(&srv, &format!("stranger-{sfx}")).await;
    let other = json!({ "scope_id": id, "key": "k", "updated_at": 1 });
    let (s, _) = channel(&srv, "secret-key", Some(&service), Some(&stranger), other).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "WRITE is checked again");
    let gone = json!({ "scope_id": id, "key": "api_key", "updated_at": null });
    let (s, _) = channel(&srv, "secret-key", Some(&service), Some(&token), gone).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = srv.get(&ext(&owner), &path).await;
    assert_eq!(v["secrets"], json!([]));
}
