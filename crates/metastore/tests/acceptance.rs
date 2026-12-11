//! Acceptance criteria (business-spec acceptance_criteria) against the real
//! dev stack: Postgres, OpenFGA and RustFS from dev/compose.yaml. Every test
//! uses unique names and principals, so the suite can rerun on the same stack.

mod common;

use std::collections::BTreeSet;

use chrono::Utc;
use common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn table_path(c: &str, t: &str) -> String {
    format!("/2.1/unity-catalog/tables/{c}.s.{t}")
}

fn ice_table(c: &str, t: &str) -> String {
    format!("{}/{t}", tables_path(c, "s"))
}

// covers("AC-PERM-01")
#[tokio::test]
async fn select_needs_use_schema_and_use_catalog() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    let t = format!("{c}.s.t");

    srv.grant(&job(&owner), "table", &t, &carol, &["SELECT"])
        .await;
    assert_eq!(
        srv.get(&job(&carol), &table_path(&c, "t")).await.0,
        StatusCode::FORBIDDEN,
        "SELECT alone"
    );
    srv.grant(&job(&owner), "catalog", &c, &carol, &["USE CATALOG"])
        .await;
    assert_eq!(
        srv.get(&job(&carol), &table_path(&c, "t")).await.0,
        StatusCode::FORBIDDEN,
        "no USE SCHEMA"
    );
    srv.grant(
        &job(&owner),
        "schema",
        &format!("{c}.s"),
        &carol,
        &["USE_SCHEMA"],
    )
    .await;
    let (s, v) = srv.get(&job(&carol), &table_path(&c, "t")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["columns"][0]["name"], "id");
}

// covers("AC-PERM-02")
#[tokio::test]
async fn catalog_select_applies_to_tables_created_later() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.grant(
        &job(&owner),
        "catalog",
        &c,
        &carol,
        &["USE CATALOG", "USE SCHEMA", "SELECT"],
    )
    .await;
    srv.table(&job(&owner), &c, "s", "later").await;
    let (s, v) = srv.get(&job(&carol), &table_path(&c, "later")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

// covers("AC-PERM-03")
#[tokio::test]
async fn catalog_owner_manages_children_but_cannot_read_them() {
    let srv = Server::start().await;
    let sfx = unique();
    let (alice, bob, dave) = (
        format!("alice-{sfx}"),
        format!("bob-{sfx}"),
        format!("dave-{sfx}"),
    );
    let c = srv.catalog(&alice, &sfx).await;
    srv.grant(
        &job(&alice),
        "catalog",
        &c,
        &bob,
        &["USE CATALOG", "CREATE SCHEMA"],
    )
    .await;
    let (s, v) = srv
        .post(
            &job(&bob),
            "/2.1/unity-catalog/schemas",
            json!({ "name": "sb", "catalog_name": c }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let created = srv.table(&job(&bob), &c, "sb", "tb").await;
    assert!(created["metadata-location"].is_string());
    let full = format!("{c}.sb.tb");

    let (s, _) = srv
        .get(&job(&alice), &format!("/2.1/unity-catalog/tables/{full}"))
        .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "owner of the catalog has no data access"
    );
    let (s, _) = srv
        .get(&job(&alice), &format!("{}/tb", tables_path(&c, "sb")))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no Iceberg load either");
    srv.grant(&job(&alice), "table", &full, &dave, &["SELECT"])
        .await;
    let (s, v) = srv
        .get(
            &job(&alice),
            &format!("/2.1/unity-catalog/permissions/table/{full}"),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v["privilege_assignments"][0]["principal"],
        dave.as_str(),
        "MANAGE holders see every grant"
    );
    let (s, _) = srv
        .call(
            &job(&alice),
            Method::DELETE,
            &format!("{}/tb", tables_path(&c, "sb")),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "and may drop it");
}

// covers("AC-PERM-04")
#[tokio::test]
async fn all_privileges_never_confers_manage() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, dave, eve) = (
        format!("owner-{sfx}"),
        format!("dave-{sfx}"),
        format!("eve-{sfx}"),
    );
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    srv.grant(&job(&owner), "catalog", &c, &dave, &["ALL PRIVILEGES"])
        .await;
    srv.grant(
        &job(&owner),
        "table",
        &format!("{c}.s.t"),
        &dave,
        &["ALL_PRIVILEGES"],
    )
    .await;
    assert_eq!(
        srv.get(&job(&dave), &table_path(&c, "t")).await.0,
        StatusCode::OK,
        "ALL PRIVILEGES reads"
    );
    for (kind, name) in [
        ("table", format!("{c}.s.t")),
        ("schema", format!("{c}.s")),
        ("catalog", c.clone()),
    ] {
        let (s, _) = srv
            .change(&job(&dave), kind, &name, &eve, &["SELECT"], &[])
            .await;
        assert_eq!(
            s,
            StatusCode::FORBIDDEN,
            "ALL PRIVILEGES granted MANAGE on {kind}"
        );
    }
    let (s, _) = srv
        .call(&job(&dave), Method::DELETE, &ice_table(&c, "t"), None)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "nor drop");
}

// covers("AC-PERM-07")
#[tokio::test]
async fn revoke_takes_effect_on_the_next_request() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, carol) = (format!("owner-{sfx}"), format!("carol-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    srv.table(&job(&owner), &c, "s", "t").await;
    srv.grant(
        &job(&owner),
        "catalog",
        &c,
        &carol,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    let t = format!("{c}.s.t");
    for round in 0..5 {
        srv.grant(&job(&owner), "table", &t, &carol, &["SELECT"])
            .await;
        assert_eq!(
            srv.get(&job(&carol), &table_path(&c, "t")).await.0,
            StatusCode::OK,
            "round {round}: grant"
        );
        let (s, _) = srv
            .change(&job(&owner), "table", &t, &carol, &[], &["SELECT"])
            .await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(
            srv.get(&job(&carol), &table_path(&c, "t")).await.0,
            StatusCode::FORBIDDEN,
            "round {round}: revoke"
        );
    }
}

// covers("AC-PERM-08")
#[tokio::test]
async fn external_engines_need_external_use_schema() {
    let srv = Server::start().await;
    let sfx = unique();
    let (owner, dave) = (format!("owner-{sfx}"), format!("dave-{sfx}"));
    let c = srv.catalog(&owner, &sfx).await;
    let created = srv.table(&job(&owner), &c, "s", "t").await;
    let table_id = srv.get(&job(&owner), &table_path(&c, "t")).await.1["table_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        created["config"]["s3.session-token"].is_string(),
        "internal creator gets credentials"
    );
    srv.grant(&job(&owner), "catalog", &c, &dave, &["ALL PRIVILEGES"])
        .await;
    let creds = |token: String| {
        let srv = &srv;
        let body = json!({ "table_id": table_id, "operation": "READ" });
        async move {
            srv.post(
                &token,
                "/2.1/unity-catalog/temporary-table-credentials",
                body,
            )
            .await
            .0
        }
    };

    for who in [&owner, &dave] {
        assert_eq!(
            creds(ext(who)).await,
            StatusCode::FORBIDDEN,
            "{who}: external without EXTERNAL USE SCHEMA"
        );
        assert_eq!(
            srv.get(&ext(who), &ice_table(&c, "t")).await.0,
            StatusCode::FORBIDDEN,
            "{who}: Iceberg load"
        );
        assert_eq!(
            creds(job(who)).await,
            StatusCode::OK,
            "{who}: platform workers do not need it"
        );
    }
    srv.grant(
        &job(&owner),
        "schema",
        &format!("{c}.s"),
        &dave,
        &["EXTERNAL USE SCHEMA"],
    )
    .await;
    assert_eq!(creds(ext(&dave)).await, StatusCode::OK);
    let (s, v) = srv.get(&ext(&dave), &ice_table(&c, "t")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["config"]["s3.access-key-id"].is_string());
    assert_eq!(
        creds(ext(&owner)).await,
        StatusCode::FORBIDDEN,
        "ownership never implies it"
    );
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
        "catalog",
        &c,
        &carol,
        &["USE CATALOG", "USE SCHEMA"],
    )
    .await;
    for t in &visible {
        srv.grant(
            &job(&owner),
            "table",
            &format!("{c}.s.{t}"),
            &carol,
            &["SELECT"],
        )
        .await;
    }
    for page_size in [1, 2, 0] {
        let (mut seen, mut token, mut empty_pages) = (Vec::new(), None::<String>, 0);
        loop {
            let mut path = format!(
                "/2.1/unity-catalog/tables?catalog_name={c}&schema_name=s&max_results={page_size}"
            );
            if let Some(t) = &token {
                path.push_str(&format!("&page_token={t}"));
            }
            let (s, v) = srv.get(&job(&carol), &path).await;
            assert_eq!(s, StatusCode::OK, "{v}");
            let page: Vec<String> = v["tables"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect();
            token = v["next_page_token"].as_str().map(String::from);
            if page.is_empty() && token.is_some() {
                empty_pages += 1;
            }
            seen.extend(page);
            if token.is_none() {
                break;
            }
        }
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
    let (mut catalogs, mut token) = (Vec::new(), None::<String>);
    loop {
        let path = match &token {
            Some(t) => format!("/2.1/unity-catalog/catalogs?page_token={t}"),
            None => "/2.1/unity-catalog/catalogs".to_string(),
        };
        let (_, v) = srv.get(&job(&carol), &path).await;
        catalogs.extend(
            v["catalogs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["name"].as_str().unwrap().to_string()),
        );
        token = v["next_page_token"].as_str().map(String::from);
        if token.is_none() {
            break;
        }
    }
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
    let key = |t: &Value, file: &str| -> (String, String) {
        let loc = t["storage_location"]
            .as_str()
            .unwrap()
            .strip_prefix("s3://")
            .unwrap()
            .to_string();
        let (bucket, prefix) = loc.split_once('/').unwrap();
        (bucket.to_string(), format!("{prefix}/data/{file}"))
    };
    let service = srv.s3(None);
    let (bucket, a_obj) = key(&ta, "probe.txt");
    let (_, b_obj) = key(&tb, "probe.txt");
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

    for (op, can_write) in [("READ", false), ("READ_WRITE", true)] {
        let body = json!({ "table_id": ta["table_id"], "operation": op });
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
        let (a, sk, tok) = temp_creds(&v);
        let vended = srv.s3(Some((&a, &sk, &tok)));
        assert_eq!(
            vended.get(&bucket, &a_obj).await.unwrap().unwrap(),
            b"a",
            "{op}: own table readable"
        );
        assert!(
            vended.get(&bucket, &b_obj).await.unwrap().is_err(),
            "{op}: sibling table denied"
        );
        let (_, a_new) = key(&ta, &format!("{op}.txt"));
        let (_, b_new) = key(&tb, &format!("{op}.txt"));
        assert_eq!(
            vended
                .put(&bucket, &a_new, b"x".to_vec())
                .await
                .unwrap()
                .is_success(),
            can_write,
            "{op}: write own"
        );
        assert!(
            !vended
                .put(&bucket, &b_new, b"x".to_vec())
                .await
                .unwrap()
                .is_success(),
            "{op}: sibling write denied"
        );
    }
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
    let acl = |who: &str, level: &str| json!({ "changes": [{ "principal": who, "add": [level] }] });

    assert_eq!(srv.get(&ext(&bob), &path).await.0, StatusCode::FORBIDDEN);
    let (s, _) = srv
        .call(
            &ext(&alice),
            Method::PATCH,
            &format!("{path}/permissions"),
            Some(acl(&bob, "CAN_VIEW")),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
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
    let (s, _) = srv
        .call(
            &ext(&alice),
            Method::PATCH,
            &format!("{path}/permissions"),
            Some(acl(&carol, "CAN_MANAGE_RUN")),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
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
            "table",
            &format!("{c}.s.t"),
            "x",
            &["USE CATALOG"],
            &[],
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
