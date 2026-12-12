//! Acceptance criteria of listing, credential vending, job ACLs, errors and
//! Iceberg commits (business-spec acceptance_criteria) against the real dev
//! stack. Every test uses unique names and principals, so the suite can
//! rerun on the same stack.

#![cfg(test)]

mod common;

use std::collections::BTreeSet;

use chrono::Utc;
use common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// Every table name over all pages, and how many pages were empty with a token.
async fn page_through(srv: &Server, token: &str, c: &str, page_size: u32) -> (Vec<String>, usize) {
    let (mut seen, mut next, mut empty_pages) = (Vec::new(), None::<String>, 0);
    loop {
        let mut path = format!(
            "/2.1/unity-catalog/tables?catalog_name={c}&schema_name=s&max_results={page_size}"
        );
        if let Some(t) = &next {
            path.push_str(&format!("&page_token={t}"));
        }
        let (s, v) = srv.get(token, &path).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let page: Vec<String> = v["tables"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        next = v["next_page_token"].as_str().map(String::from);
        if page.is_empty() && next.is_some() {
            empty_pages += 1;
        }
        seen.extend(page);
        if next.is_none() {
            return (seen, empty_pages);
        }
    }
}

async fn all_catalogs(srv: &Server, token: &str) -> Vec<String> {
    let (mut catalogs, mut next) = (Vec::new(), None::<String>);
    loop {
        let path = match &next {
            Some(t) => format!("/2.1/unity-catalog/catalogs?page_token={t}"),
            None => "/2.1/unity-catalog/catalogs".to_string(),
        };
        let (_, v) = srv.get(token, &path).await;
        catalogs.extend(
            v["catalogs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["name"].as_str().unwrap().to_string()),
        );
        next = v["next_page_token"].as_str().map(String::from);
        if next.is_none() {
            return catalogs;
        }
    }
}

// covers("AC-LIST-01")
#[tokio::test]
async fn paging_returns_exactly_the_visible_tables() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    let names: Vec<String> = (0..12).map(|i| format!("t{i:02}")).collect();
    for n in &names {
        srv.table(&job(&owner), &c, "s", n).await;
    }
    let visible: BTreeSet<String> = ["t01", "t07", "t11"]
        .into_iter()
        .map(String::from)
        .collect();
    srv.grant(
        &job(&owner),
        ("catalog", &c),
        &carol,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    for t in &visible {
        srv.grant(
            &job(&owner),
            ("table", &format!("{c}.s.{t}")),
            &carol,
            &["SELECT"],
        )
        .await;
    }
    for page_size in [1, 2, 0] {
        let (seen, empty_pages) = page_through(&srv, &job(&carol), &c, page_size).await;
        assert_eq!(
            seen.iter().cloned().collect::<BTreeSet<_>>(),
            visible,
            "page size {page_size}"
        );
        assert_eq!(
            seen.len(),
            visible.len(),
            "no duplicates (page size {page_size})"
        );
        if page_size == 1 {
            assert!(
                empty_pages > 0,
                "the scan budget should produce an empty page with a token"
            );
        }
    }
    let catalogs = all_catalogs(&srv, &job(&carol)).await;
    assert_eq!(
        catalogs,
        vec![c],
        "carol browses exactly the catalog she may use"
    );
}

fn temp_creds(v: &Value) -> (String, String, String) {
    let a = &v["aws_temp_credentials"];
    (
        a["access_key_id"].as_str().unwrap().into(),
        a["secret_access_key"].as_str().unwrap().into(),
        a["session_token"].as_str().unwrap().into(),
    )
}

// covers("AC-CRED-01")
#[tokio::test]
async fn credentials_cover_one_table_location_for_at_most_an_hour() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "ta").await;
    srv.table(&job(&owner), &c, "s", "tb").await;
    let info = |t: &'static str| {
        let srv = &srv;
        let path = table_path(&c, t);
        let owner = owner.clone();
        async move { srv.get(&job(&owner), &path).await.1 }
    };
    let (ta, tb) = (info("ta").await, info("tb").await);
    let service = srv.s3(None);
    let (bucket, a_obj) = object_key(&ta, "probe.txt");
    let (_, b_obj) = object_key(&tb, "probe.txt");
    assert!(
        service
            .put(&bucket, &a_obj, b"a".to_vec())
            .await
            .unwrap()
            .is_success()
    );
    assert!(
        service
            .put(&bucket, &b_obj, b"b".to_vec())
            .await
            .unwrap()
            .is_success()
    );
    let probe = Probe {
        ta,
        tb,
        bucket,
        a_obj,
        b_obj,
    };
    for (op, can_write) in [("READ", false), ("READ_WRITE", true)] {
        let body = json!({ "table_id": probe.ta["table_id"], "operation": op });
        let (s, v) = srv
            .post(
                &job(&owner),
                "/2.1/unity-catalog/temporary-table-credentials",
                body,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let now = Utc::now().timestamp_millis();
        let exp = v["expiration_time"].as_i64().unwrap();
        assert!(
            exp > now && exp <= now + 3_600_000 + 60_000,
            "expires within one hour: {exp} vs {now}"
        );
        assert_eq!(
            v["external_location_settings"]["s3_compatible"]["path_style_access"],
            true
        );
        probe.check(&srv, &v, op, can_write).await;
    }
}

/// (bucket, key) of `file` under a table's data directory.
fn object_key(t: &Value, file: &str) -> (String, String) {
    let loc = t["storage_location"]
        .as_str()
        .unwrap()
        .strip_prefix("s3://")
        .unwrap()
        .to_string();
    let (bucket, prefix) = loc.split_once('/').unwrap();
    (bucket.to_string(), format!("{prefix}/data/{file}"))
}

/// Two sibling tables with one probe object each.
struct Probe {
    ta: Value,
    tb: Value,
    bucket: String,
    a_obj: String,
    b_obj: String,
}

impl Probe {
    /// Vended credentials reach table a only, and write only with READ_WRITE.
    async fn check(&self, srv: &Server, v: &Value, op: &str, can_write: bool) {
        let (a, sk, tok) = temp_creds(v);
        let vended = srv.s3(Some((&a, &sk, &tok)));
        let bucket = &self.bucket;
        assert_eq!(
            vended.get(bucket, &self.a_obj).await.unwrap().unwrap(),
            b"a",
            "{op}: own table readable"
        );
        assert!(
            vended.get(bucket, &self.b_obj).await.unwrap().is_err(),
            "{op}: sibling table denied"
        );
        let (_, a_new) = object_key(&self.ta, &format!("{op}.txt"));
        let (_, b_new) = object_key(&self.tb, &format!("{op}.txt"));
        let wrote = vended
            .put(bucket, &a_new, b"x".to_vec())
            .await
            .unwrap()
            .is_success();
        assert_eq!(wrote, can_write, "{op}: write own");
        let wrote = vended
            .put(bucket, &b_new, b"x".to_vec())
            .await
            .unwrap()
            .is_success();
        assert!(!wrote, "{op}: sibling write denied");
    }
}

async fn set_acl(srv: &Server, token: &str, job_path: &str, who: &str, level: &str) {
    let body = json!({ "changes": [{ "principal": who, "add": [level] }] });
    let (s, v) = srv
        .call(
            token,
            Method::PATCH,
            &format!("{job_path}/permissions"),
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

// covers("AC-JOB-02")
#[tokio::test]
async fn can_view_reads_a_job_and_can_manage_run_cancels_it() {
    let srv = Server::start().await;
    let sfx = unique();
    let (alice, bob, carol) = (
        format!("alice-{sfx}"),
        format!("bob-{sfx}"),
        format!("carol-{sfx}"),
    );
    let (s, v) = srv
        .post(
            &ext(&alice),
            "/1.0/lake/jobs",
            json!({ "kind": "transform" }),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["status"], "pending");
    let id = v["id"].as_str().unwrap().to_string();
    let path = format!("/1.0/lake/jobs/{id}");

    assert_eq!(srv.get(&ext(&bob), &path).await.0, StatusCode::FORBIDDEN);
    set_acl(&srv, &ext(&alice), &path, &bob, "CAN_VIEW").await;
    assert_eq!(
        srv.get(&ext(&bob), &path).await.0,
        StatusCode::OK,
        "CAN_VIEW reads"
    );
    assert_eq!(
        srv.post(&ext(&bob), &format!("{path}/cancel"), json!({}))
            .await
            .0,
        StatusCode::FORBIDDEN,
        "but cannot cancel"
    );
    set_acl(&srv, &ext(&alice), &path, &carol, "CAN_MANAGE_RUN").await;
    let (s, v) = srv
        .post(&ext(&carol), &format!("{path}/cancel"), json!({}))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "cancelled");
    assert_eq!(
        srv.post(&ext(&carol), &format!("{path}/cancel"), json!({}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn invalid_grants_and_unknown_objects_use_business_spec_errors() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    let (s, v) = srv
        .change(
            &job(&owner),
            ("table", &format!("{c}.s.t")),
            "x",
            (&["USE CATALOG"], &[]),
        )
        .await;
    assert_eq!(
        (s, v["error_code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("INVALID_PARAMETER_VALUE"))
    );
    let (s, v) = srv.get(&job(&owner), &table_path(&c, "missing")).await;
    assert_eq!(
        (s, v["error_code"].as_str()),
        (StatusCode::NOT_FOUND, Some("NOT_FOUND"))
    );
    let (s, v) = srv
        .post(
            &job(&owner),
            "/2.1/unity-catalog/catalogs",
            json!({ "name": c }),
        )
        .await;
    assert_eq!(
        (s, v["error_code"].as_str()),
        (StatusCode::CONFLICT, Some("ALREADY_EXISTS"))
    );
    let (s, v) = srv.get(&job(&owner), &ice_table(&c, "missing")).await;
    assert_eq!(
        (s, v["error"]["type"].as_str()),
        (StatusCode::NOT_FOUND, Some("NoSuchTableException"))
    );
    let (s, _) = srv.get("nonsense", "/2.1/unity-catalog/catalogs").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_stale_iceberg_commit_is_rejected_with_commit_failed() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = format!("owner-{sfx}");
    let c = srv.catalog(&owner, &sfx).await;
    let created = srv.table(&job(&owner), &c, "s", "t").await;
    let uuid = created["metadata"]["table-uuid"].clone();
    let set_prop = |k: &str| {
        json!({
            "requirements": [{ "type": "assert-table-uuid", "uuid": uuid },
                             { "type": "assert-last-assigned-field-id", "last-assigned-field-id": 2 }],
            "updates": [{ "action": "set-properties", "updates": { k: "1" } }]
        })
    };
    let (s, v) = srv
        .post(&job(&owner), &ice_table(&c, "t"), set_prop("a"))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(
        v["metadata-location"]
            .as_str()
            .unwrap()
            .contains("/metadata/00001-")
    );
    let stale = json!({
        "requirements": [{ "type": "assert-table-uuid", "uuid": "00000000-0000-0000-0000-000000000001" }],
        "updates": []
    });
    let (s, v) = srv.post(&job(&owner), &ice_table(&c, "t"), stale).await;
    assert_eq!(
        (s, v["error"]["type"].as_str()),
        (StatusCode::CONFLICT, Some("CommitFailedException"))
    );
}
