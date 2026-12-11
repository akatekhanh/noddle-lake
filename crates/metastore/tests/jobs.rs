//! listJobs against the dev stack: CAN_VIEW (direct and through a group),
//! workspace admins (CAN_MANAGE on every job of their workspace through the
//! job -> workspace tuple), workspace isolation, paging over filtered-out stretches,
//! the state filter, and the payload and caller_level of listJobs and getJob.

#![cfg(test)]

mod common;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const GROUPS: &str = "/2.0/preview/scim/v2/Groups";

/// An external engine acting for `who` from workspace `ws`.
fn as_in(who: &str, ws: &str) -> String {
    format!("{}@{ws}", ext(who))
}

/// Submit a job; returns its id.
async fn submit(srv: &Server, token: &str, body: Value) -> String {
    let (s, v) = srv.post(token, "/1.0/lake/jobs", body).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["caller_level"], "IS_OWNER", "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn set_acl(srv: &Server, token: &str, id: &str, who: &str, level: &str) {
    let body = json!({ "changes": [{ "principal": who, "add": [level] }] });
    let path = format!("/1.0/lake/jobs/{id}/permissions");
    let (s, v) = srv.patch(token, &path, body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// Every page of listJobs (with `query`); also the empty pages that continued.
async fn list_all(srv: &Server, token: &str, query: &str) -> (Vec<Value>, usize) {
    let (mut seen, mut next, mut empty) = (Vec::new(), None::<String>, 0);
    loop {
        let path = match &next {
            Some(t) => format!("/1.0/lake/jobs?{query}&page_token={t}"),
            None => format!("/1.0/lake/jobs?{query}"),
        };
        let (s, v) = srv.get(token, &path).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let jobs = v["jobs"].as_array().unwrap().clone();
        next = v["next_page_token"].as_str().map(String::from);
        if jobs.is_empty() && next.is_some() {
            empty += 1;
        }
        seen.extend(jobs);
        if next.is_none() {
            return (seen, empty);
        }
    }
}

fn ids(jobs: &[Value]) -> Vec<String> {
    jobs.iter()
        .map(|j| j["id"].as_str().unwrap().to_string())
        .collect()
}

fn levels(jobs: &[Value]) -> Vec<Value> {
    jobs.iter().map(|j| j["caller_level"].clone()).collect()
}

/// Workspace `w<sfx>` with alice, bob and carol as members, dana as admin and
/// carol in group `g<sfx>`; eight jobs of alice, oldest first (one sql).
struct Fixture {
    ws: String,
    ws_id: String,
    group: String,
    jobs: Vec<String>,
}

async fn fixture(srv: &Server, sfx: &str) -> Fixture {
    let ws = format!("w{sfx}");
    let ws_id = srv.workspace(&ws).await;
    for who in ["alice", "bob", "carol"] {
        srv.add_member(&ws_id, &format!("{who}-{sfx}"), "MEMBER")
            .await;
    }
    srv.add_member(&ws_id, &format!("dana-{sfx}"), "WORKSPACE_ADMIN")
        .await;
    let group = format!("g{sfx}");
    let body = json!({ "displayName": group, "members": [{ "value": format!("carol-{sfx}") }] });
    let (s, v) = srv.post(&admin(), GROUPS, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let alice = as_in(&format!("alice-{sfx}"), &ws);
    let sql = json!({ "kind": "sql", "payload": { "catalog": "c", "sql": "SELECT 1" } });
    let mut jobs = vec![submit(srv, &alice, sql).await];
    for i in 1..8 {
        let body = json!({ "kind": "transform", "payload": { "step": i } });
        jobs.push(submit(srv, &alice, body).await);
    }
    Fixture {
        ws,
        ws_id,
        group,
        jobs,
    }
}

// covers("AC-LIST-01")
#[tokio::test]
async fn can_view_holders_page_through_exactly_their_jobs() {
    let srv = Server::start().await;
    let sfx = unique();
    let f = fixture(&srv, &sfx).await;
    let alice = as_in(&format!("alice-{sfx}"), &f.ws);
    let bob = format!("bob-{sfx}");
    set_acl(&srv, &alice, &f.jobs[0], &bob, "CAN_VIEW").await;
    set_acl(&srv, &alice, &f.jobs[7], &bob, "CAN_MANAGE_RUN").await;
    set_acl(&srv, &alice, &f.jobs[3], &f.group, "CAN_VIEW").await;

    let (seen, empty) = list_all(&srv, &as_in(&bob, &f.ws), "max_results=1").await;
    assert_eq!(ids(&seen), [f.jobs[7].clone(), f.jobs[0].clone()]);
    assert!(empty > 0, "a filtered-out stretch continues the listing");
    assert_eq!(levels(&seen), [json!("CAN_MANAGE_RUN"), json!("CAN_VIEW")]);
    assert_eq!(
        seen[1]["payload"],
        json!({ "catalog": "c", "sql": "SELECT 1" })
    );
    assert_eq!(seen[0]["payload"], json!({ "step": 7 }));

    let carol = as_in(&format!("carol-{sfx}"), &f.ws);
    let (seen, _) = list_all(&srv, &carol, "max_results=0").await;
    assert_eq!(ids(&seen), [f.jobs[3].clone()], "a group grant counts");
    assert_eq!(levels(&seen), [json!("CAN_VIEW")]);

    let path = format!("/1.0/lake/jobs/{}", f.jobs[0]);
    let (s, v) = srv.get(&as_in(&bob, &f.ws), &path).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["caller_level"], "CAN_VIEW");
    assert_eq!(v["payload"]["sql"], "SELECT 1");
}

// covers("AC-WS-01")
#[tokio::test]
async fn admins_see_their_whole_workspace_and_nothing_crosses_workspaces() {
    let srv = Server::start().await;
    let sfx = unique();
    let f = fixture(&srv, &sfx).await;
    let mut newest_first = f.jobs.clone();
    newest_first.reverse();

    let dana = as_in(&format!("dana-{sfx}"), &f.ws);
    let (seen, _) = list_all(&srv, &dana, "max_results=3").await;
    assert_eq!(ids(&seen), newest_first, "a workspace admin sees every job");
    assert!(levels(&seen).iter().all(|l| *l == "CAN_MANAGE"), "{seen:?}");

    let alice = format!("alice-{sfx}");
    let (seen, _) = list_all(&srv, &as_in(&alice, &f.ws), "max_results=0").await;
    assert_eq!(ids(&seen), newest_first);
    assert!(levels(&seen).iter().all(|l| *l == "IS_OWNER"));

    // A job of alice in another workspace never shows up in w<sfx>, and the
    // w<sfx> jobs never show up there.
    let ws2 = format!("x{sfx}");
    let ws2_id = srv.workspace(&ws2).await;
    srv.add_member(&ws2_id, &alice, "MEMBER").await;
    let elsewhere = as_in(&alice, &ws2);
    let other = submit(&srv, &elsewhere, json!({ "kind": "transform" })).await;
    let (seen, _) = list_all(&srv, &elsewhere, "max_results=0").await;
    assert_eq!(ids(&seen), std::slice::from_ref(&other));
    let (seen, _) = list_all(&srv, &as_in(&alice, &f.ws), "max_results=0").await;
    assert!(!ids(&seen).contains(&other));

    let eve = as_in(&format!("eve-{sfx}"), &f.ws);
    let (s, v) = srv.get(&eve, "/1.0/lake/jobs").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a non-member is denied: {v}");
}

#[tokio::test]
async fn the_state_filter_and_bad_parameters() {
    let srv = Server::start().await;
    let sfx = unique();
    let f = fixture(&srv, &sfx).await;
    let alice = as_in(&format!("alice-{sfx}"), &f.ws);
    let cancel = format!("/1.0/lake/jobs/{}/cancel", f.jobs[2]);
    let (s, v) = srv.post(&alice, &cancel, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["caller_level"], "IS_OWNER");

    let (seen, _) = list_all(&srv, &alice, "state=cancelled").await;
    assert_eq!(ids(&seen), [f.jobs[2].clone()]);
    // The sql job may be claimed by an agent of the shared stack; the
    // transform jobs stay pending.
    let (seen, _) = list_all(&srv, &alice, "state=pending").await;
    assert!(seen.iter().all(|j| j["status"] == "pending"), "{seen:?}");
    let pending = ids(&seen);
    assert!(f.jobs[3..].iter().all(|id| pending.contains(id)));
    assert!(!pending.contains(&f.jobs[2]));

    for query in ["state=done", "max_results=-1", "page_token=bm9wZQ"] {
        let (s, v) = srv.get(&alice, &format!("/1.0/lake/jobs?{query}")).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{query}: {v}");
    }
}

// covers("AC-WS-01")
#[tokio::test]
async fn a_workspace_admin_manages_jobs_of_that_workspace_only() {
    let srv = Server::start().await;
    let sfx = unique();
    let f = fixture(&srv, &sfx).await;
    let dana = as_in(&format!("dana-{sfx}"), &f.ws);
    let job = format!("/1.0/lake/jobs/{}", f.jobs[4]);

    let (s, v) = srv.get(&dana, &job).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["caller_level"], "CAN_MANAGE");
    let (s, v) = srv.get(&dana, &format!("{job}/permissions")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.post(&dana, &format!("{job}/cancel"), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "cancelled");
    assert_eq!(v["caller_level"], "CAN_MANAGE");

    // A plain member without a grant gets nothing.
    let bob = as_in(&format!("bob-{sfx}"), &f.ws);
    let other = format!("/1.0/lake/jobs/{}", f.jobs[5]);
    let (s, v) = srv.get(&bob, &other).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");

    // Administering another workspace confers nothing here: frank is
    // WORKSPACE_ADMIN of x<sfx> and only a MEMBER of w<sfx>.
    let frank = format!("frank-{sfx}");
    let ws2 = format!("x{sfx}");
    let ws2_id = srv.workspace(&ws2).await;
    srv.add_member(&ws2_id, &frank, "WORKSPACE_ADMIN").await;
    srv.add_member(&f.ws_id, &frank, "MEMBER").await;
    let in_w = as_in(&frank, &f.ws);
    let (s, v) = srv.get(&in_w, &other).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let (s, v) = srv.post(&in_w, &format!("{other}/cancel"), json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let (seen, _) = list_all(&srv, &in_w, "max_results=0").await;
    assert!(seen.is_empty(), "{seen:?}");
    // From x<sfx>, a job of w<sfx> does not exist.
    let (s, v) = srv.get(&as_in(&frank, &ws2), &other).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
}
