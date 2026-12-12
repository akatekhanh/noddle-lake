//! The audit log end to end (business-spec audit): one event per API call
//! through the real HTTP stack, the listings' permissions, and the database
//! roles' append-only rights. Needs the dev stack.

#![cfg(test)]

mod common;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::{Connection, Executor, PgConnection};

/// The account-level events of `path`, newest first, as the admin sees them.
async fn events_of(srv: &Server, query: &str, path: &str) -> Vec<Value> {
    let (s, v) = srv
        .get(
            &admin(),
            &format!("/1.0/lake/audit-events?max_results=1000&{query}"),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["path"] == format!("/api{path}"))
        .cloned()
        .collect()
}

fn one(events: Vec<Value>, what: &str) -> Value {
    assert_eq!(events.len(), 1, "{what}: exactly one event: {events:?}");
    events.into_iter().next().unwrap()
}

// covers("AC-AUDIT-01")
#[tokio::test]
async fn every_call_leaves_exactly_one_event() {
    let srv = Server::start().await;
    let sfx = unique();
    let alice = format!("alice-{sfx}");
    denied_keeps_its_marked_body(&srv, &sfx, &alice).await;
    unmarked_bodies_stay_out(&srv, &sfx, &alice).await;
    invalid_and_unknown_calls(&srv, &sfx, &alice).await;
}

/// Denied, with a marked body kept although the call failed.
async fn denied_keeps_its_marked_body(srv: &Server, sfx: &str, alice: &str) {
    let body = json!({ "name": format!("c_{sfx}"), "comment": "audited" });
    let create = "/2.1/unity-catalog/catalogs";
    let resp = srv
        .http
        .post(format!("{}{create}", srv.base))
        .bearer_auth(job(alice))
        .header("User-Agent", format!("lake-test/{sfx}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let q = format!("principal={alice}&action=createCatalog");
    let e = one(events_of(srv, &q, create).await, "denied");
    assert_eq!(e["service"], "catalog");
    assert_eq!(
        (e["status_code"].as_i64(), e["method"].as_str()),
        (Some(403), Some("POST"))
    );
    assert_eq!(e["error_code"], "PERMISSION_DENIED");
    assert_eq!(e["request_params"], body);
    assert_eq!(e["internal"], true);
    assert_eq!(e["user_agent"], format!("lake-test/{sfx}"));
    assert!(
        e["source_address"]
            .as_str()
            .unwrap()
            .starts_with("127.0.0.1:")
    );
    assert!(e["workspace_id"].is_string());
    assert!(!e.to_string().contains("devjob:"), "never a token");
}

/// Unmarked: the body stays out; an unauthenticated call has no caller.
async fn unmarked_bodies_stay_out(srv: &Server, sfx: &str, alice: &str) {
    let sql = json!({ "kind": "sql", "payload": { "catalog": "c", "sql": "SELECT 1" } });
    let (s, _) = srv.post(&job(alice), "/1.0/lake/jobs", sql).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let q = format!("principal={alice}&action=submitJob");
    let e = one(events_of(srv, &q, "/1.0/lake/jobs").await, "submit");
    assert!(
        e["request_params"].is_null() && e["error_code"].is_null(),
        "{e}"
    );
    let path = format!("/2.1/unity-catalog/catalogs/c_{sfx}");
    srv.get(&ext(alice), &path).await;
    let e = one(
        events_of(srv, &format!("principal={alice}&action=getCatalog"), &path).await,
        "get",
    );
    assert_eq!(
        (e["internal"].as_bool(), e["request_params"].is_null()),
        (Some(false), true)
    );

    // Unauthenticated: no principal, no workspace.
    let (s, _) = srv.get("dev:", &path).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let failed = events_of(srv, "action=getCatalog&outcome=failure", &path).await;
    let e = failed.iter().find(|e| e["status_code"] == 401).unwrap();
    assert!(
        e["principal"].is_null() && e["workspace_id"].is_null(),
        "{e}"
    );
    assert_eq!(e["error_code"], "UNAUTHENTICATED");
}

/// Invalid, and a path no operation serves.
async fn invalid_and_unknown_calls(srv: &Server, sfx: &str, alice: &str) {
    let (s, _) = srv
        .get(&admin(), "/1.0/lake/audit-events?outcome=maybe")
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let nowhere = format!("/1.0/lake/nowhere-{sfx}");
    let (s, _) = srv.get(&job(alice), &nowhere).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let e = one(
        events_of(srv, "action=unknown", &nowhere).await,
        "unknown path",
    );
    assert_eq!(
        (e["service"].as_str(), e["status_code"].as_i64()),
        (Some("unknown"), Some(404))
    );
    let invalid = events_of(
        srv,
        "action=listAuditEvents&outcome=failure",
        "/1.0/lake/audit-events",
    )
    .await;
    assert!(
        invalid
            .iter()
            .any(|e| e["error_code"] == "INVALID_PARAMETER_VALUE")
    );
}

// covers("AC-AUDIT-02")
#[tokio::test]
async fn audit_events_are_append_only_for_every_role() {
    let srv = Server::start().await;
    let mut conn = PgConnection::connect(&srv.env.database_url).await.unwrap();
    // WHERE false: nothing would change even if a statement were allowed.
    for role in ["lake_app", "lake_scheduler"] {
        conn.execute(format!("SET ROLE {role}").as_str())
            .await
            .unwrap();
        let update = conn
            .execute("UPDATE audit_events SET status_code = 0 WHERE false")
            .await;
        assert!(update.is_err(), "{role} updated an audit event");
        conn.execute("RESET ROLE").await.unwrap();
    }
    conn.execute("SET ROLE lake_app").await.unwrap();
    let delete = conn.execute("DELETE FROM audit_events WHERE false").await;
    assert!(delete.is_err(), "lake_app deleted an audit event");
    conn.execute("RESET ROLE").await.unwrap();
    let owner = conn
        .execute("UPDATE audit_events SET status_code = 0 WHERE false")
        .await;
    assert!(owner.is_err(), "the trigger refuses even the owner");
    // No operation changes an event: the listings are the only routes.
    for r in lake_metastore::adapters::http::all_routes() {
        if r.path.contains("audit-events") {
            assert_eq!(r.method, "get", "{}", r.operation);
        }
    }
}

// covers("AC-AUDIT-03")
#[tokio::test]
async fn account_and_workspace_admins_list_their_events_only() {
    let srv = Server::start().await;
    let sfx = unique();
    let name = format!("audit-{sfx}");
    let ws = srv.workspace(&name).await;
    let (wadmin, member) = (format!("wadmin-{sfx}"), format!("member-{sfx}"));
    srv.add_member(&ws, &wadmin, "WORKSPACE_ADMIN").await;
    srv.add_member(&ws, &member, "MEMBER").await;
    let mine = format!("/1.0/lake/workspaces/{ws}");
    srv.get(&job(&format!("{member}@{name}")), &mine).await;
    srv.get(&job(&member), "/1.0/lake/me").await;

    let listing = format!("/1.0/lake/workspaces/{ws}/audit-events?max_results=1000");
    let (s, v) = srv.get(&job(&format!("{wadmin}@{name}")), &listing).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let events = v["events"].as_array().unwrap();
    assert!(events.iter().any(|e| e["principal"] == member.as_str()));
    assert!(
        events.iter().all(|e| e["workspace_id"] == ws.as_str()),
        "only its workspace"
    );
    let (s, _) = srv.get(&job(&format!("{member}@{name}")), &listing).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a member is not its admin");
    let (s, _) = srv.get(&job(&wadmin), "/1.0/lake/audit-events").await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "account listing is ACCOUNT_ADMIN only"
    );

    // Filters and keyset paging, newest first.
    let q = format!("/1.0/lake/audit-events?principal={member}&max_results=1");
    let (_, first) = srv.get(&admin(), &q).await;
    let token = first["next_page_token"].as_str().unwrap();
    let (_, second) = srv.get(&admin(), &format!("{q}&page_token={token}")).await;
    let (a, b) = (&first["events"][0], &second["events"][0]);
    assert_ne!(a["event_id"], b["event_id"]);
    assert!(a["event_time"].as_i64() >= b["event_time"].as_i64());
    let q = format!("/1.0/lake/audit-events?workspace_id={ws}&principal={member}");
    let (_, v) = srv.get(&admin(), &q).await;
    // getWorkspace and the refused workspace listing.
    assert_eq!(v["events"].as_array().unwrap().len(), 2, "{v}");
}
