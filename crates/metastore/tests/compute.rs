//! Compute against the real stack (Postgres under RLS, OpenFGA): CRUD, the
//! compute ACL ladder, start and stop, health, and the engine gate.

#![cfg(test)]

mod common;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const COMPUTES: &str = "/1.0/lake/computes";

fn pool(name: &str) -> Value {
    json!({ "name": name, "engine": "duckdb", "kind": "job_pool", "max_workers": 2 })
}

/// Name prefix to owner prefix of the computes these tests create; each
/// shares the run's suffix (`pool-<sfx>` is owned by `cowner-<sfx>`).
const MADE_BY_THESE_TESTS: [(&str, &str); 6] = [
    ("pool", "cowner"),
    ("p", "cconn"),
    ("w", "cgate"),
    ("d", "cgate"),
    ("b", "cgate"),
    ("t", "cgate"),
];

/// Delete what earlier, failed runs of these tests left behind (their
/// owners delete them). Only computes older than ten minutes go, so a test
/// running alongside keeps its own.
async fn sweep(srv: &Server) {
    let (_, all) = srv.get(&admin(), COMPUTES).await;
    let cutoff = chrono::Utc::now().timestamp_millis() - 10 * 60 * 1000;
    for c in all["computes"].as_array().into_iter().flatten() {
        let (Some(name), Some(id)) = (c["name"].as_str(), c["id"].as_str()) else {
            continue;
        };
        let Some((prefix, sfx)) = name.split_once('-') else {
            continue;
        };
        let old = c["created_at"].as_i64().is_some_and(|t| t < cutoff);
        let owner = MADE_BY_THESE_TESTS.iter().find(|(p, _)| *p == prefix);
        if let (true, 10, Some((_, owner))) = (old, sfx.len(), owner) {
            let _ = srv
                .delete(&ext(&format!("{owner}-{sfx}")), &path(id, ""))
                .await;
        }
    }
}

fn path(id: &str, rest: &str) -> String {
    format!("{COMPUTES}/{id}{rest}")
}

async fn create(srv: &Server, token: &str, body: Value) -> Value {
    let (s, v) = srv.post(token, COMPUTES, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v
}

fn names(list: &Value) -> Vec<String> {
    list["computes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn computes_are_created_shared_and_deleted_by_their_acl() {
    let srv = Server::start().await;
    sweep(&srv).await;
    let sfx = unique();
    let owner = ext(&format!("cowner-{sfx}"));
    let other_name = format!("cother-{sfx}");
    let other = ext(&other_name);
    let name = format!("pool-{sfx}");
    let c = create(&srv, &owner, pool(&name)).await;
    let id = c["id"].as_str().unwrap();
    assert_eq!(c["state"], "stopped");
    assert_eq!(c["caller_level"], "IS_OWNER");
    assert_eq!(c["size"], "X-Small");

    let (s, _) = srv.get(&other, &path(id, "")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, listed) = srv.get(&other, COMPUTES).await;
    assert!(!names(&listed).contains(&name));
    assert!(names(&listed).contains(&"default".to_string()), "{listed}");
    let (_, all) = srv.get(&admin(), COMPUTES).await;
    assert!(
        names(&all).contains(&name),
        "a workspace admin sees every compute"
    );

    let grant = json!({ "changes": [{ "principal": other_name, "add": ["CAN_USE"] }] });
    let (s, v) = srv.patch(&owner, &path(id, "/permissions"), grant).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.get(&other, &path(id, "")).await;
    assert_eq!((s, &v["caller_level"]), (StatusCode::OK, &json!("CAN_USE")));
    let (s, _) = srv
        .patch(&other, &path(id, ""), json!({ "max_workers": 3 }))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "CAN_USE does not manage");
    let (s, _) = srv.get(&other, &path(id, "/health")).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "CAN_USE does not monitor");

    let (s, v) = srv
        .patch(
            &owner,
            &path(id, ""),
            json!({ "size": "Small", "auto_stop_minutes": 5 }),
        )
        .await;
    assert_eq!((s, &v["size"]), (StatusCode::OK, &json!("Small")), "{v}");
    let (s, v) = srv.post(&owner, &path(id, "/start"), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(["starting", "running"].contains(&v["state"].as_str().unwrap()));
    let (s, v) = srv.post(&owner, &path(id, "/stop"), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = srv.get(&owner, &path(id, "/health")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!v["timeline"].as_array().unwrap().is_empty(), "{v}");

    let (s, _) = srv.delete(&other, &path(id, "")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = srv.delete(&owner, &path(id, "")).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let (s, _) = srv.get(&owner, &path(id, "")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

// covers("AC-COMP-04")
#[tokio::test]
async fn engines_kinds_and_run_modes_are_checked() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = ext(&format!("cgate-{sfx}"));
    let (s, engines) = srv.get(&owner, "/1.0/lake/engines").await;
    assert_eq!(s, StatusCode::OK, "{engines}");
    let duck = &engines["engines"][0];
    assert_eq!(
        (&duck["name"], &duck["tier"]),
        (&json!("duckdb"), &json!("native"))
    );

    let warehouse = json!({ "name": format!("w-{sfx}"), "engine": "spark", "kind": "sql_warehouse", "run_mode": "attached" });
    let (s, v) = srv.post(&owner, COMPUTES, warehouse).await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "spark runs no SQL warehouse: {v}"
    );
    let attached_duck = json!({ "name": format!("d-{sfx}"), "engine": "duckdb", "kind": "job_pool", "run_mode": "attached" });
    let (s, _) = srv.post(&owner, COMPUTES, attached_duck).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "duckdb is managed only");
    let too_big = json!({ "name": format!("b-{sfx}"), "engine": "duckdb", "kind": "job_pool", "max_workers": 99 });
    let (s, _) = srv.post(&owner, COMPUTES, too_big).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "past the compute policy");

    let enabled = engines["engines"].as_array().unwrap();
    let trino_on = enabled.iter().any(|e| e["name"] == "trino");
    let trino = json!({ "name": format!("t-{sfx}"), "engine": "trino", "kind": "sql_warehouse", "run_mode": "attached" });
    let (s, v) = srv.post(&owner, COMPUTES, trino).await;
    if trino_on {
        assert_eq!(s, StatusCode::CREATED, "{v}");
    } else {
        assert_eq!(s, StatusCode::FORBIDDEN, "the add-on is not enabled: {v}");
    }
}

#[tokio::test]
async fn managed_computes_have_no_connection_and_jobs_name_a_usable_compute() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = ext(&format!("cconn-{sfx}"));
    let c = create(&srv, &owner, pool(&format!("p-{sfx}"))).await;
    let id = c["id"].as_str().unwrap();
    let (s, v) = srv.get(&owner, &path(id, "/connection")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(v.to_string().contains("FAILED_PRECONDITION"), "{v}");

    let stranger = ext(&format!("cjob-{sfx}"));
    let job = json!({ "kind": "sql", "payload": { "catalog": "x", "sql": "SELECT 1" }, "compute_id": id });
    let (s, _) = srv.post(&stranger, "/1.0/lake/jobs", job.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no CAN_USE on the compute");
    let (s, queued) = srv.post(&owner, "/1.0/lake/jobs", job).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{queued}");
    let (_, v) = srv.get(&owner, &path(id, "")).await;
    assert_eq!(v["queued_jobs"], 1, "{v}");
    assert_ne!(
        v["state"], "stopped",
        "a queued job starts the compute: {v}"
    );
    let (s, _) = srv.delete(&owner, &path(id, "")).await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "a compute with queued jobs stays"
    );
    let job_id = queued["id"].as_str().unwrap();
    let cancel = format!("/1.0/lake/jobs/{job_id}/cancel");
    let (s, v) = srv.post(&owner, &cancel, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, _) = srv.delete(&owner, &path(id, "")).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "nothing queued any more");
}
