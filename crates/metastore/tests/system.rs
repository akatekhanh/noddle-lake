//! The system catalog end to end (business-spec system_catalog): the
//! bootstrap, the read-only rule for every caller, the reserved names, and
//! one export cycle with a fake agent. Needs the dev stack.

#![cfg(test)]

mod common;

use std::time::Duration;

use common::agent::FakeAgent;
use common::agent::proto::CompleteJob;
use common::agent::proto::agent_message::Body as In;
use common::pki::Pki;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

fn refused(what: &str, (s, v): (StatusCode, Value)) {
    assert_eq!(s, StatusCode::FORBIDDEN, "{what}: {v}");
    assert!(v.to_string().contains("read-only"), "{what}: {v}");
}

// covers("AC-SYS-02")
#[tokio::test]
async fn the_system_catalog_is_read_only_for_admins_too() {
    let srv = Server::start().await;
    let (s, v) = srv
        .get(&admin(), "/2.1/unity-catalog/catalogs/system")
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["owner"].as_str(), v["catalog_type"].as_str()),
        (Some("system"), Some("SYSTEM_CATALOG"))
    );
    assert_eq!(v["isolation_mode"], "OPEN");

    // The admin is account and metastore admin.
    let schema = json!({ "name": "mine", "catalog_name": "system" });
    refused(
        "createSchema",
        srv.post(&admin(), "/2.1/unity-catalog/schemas", schema)
            .await,
    );
    let owner = json!({ "owner": ADMIN });
    refused(
        "owner",
        srv.patch(&admin(), "/2.1/unity-catalog/catalogs/system", owner)
            .await,
    );
    let ns = json!({ "namespace": ["access"] });
    let path = "/2.1/unity-catalog/iceberg/v1/catalogs/system/namespaces";
    let (s, v) = srv.post(&admin(), path, ns).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "createNamespace: {v}");
    let filter = json!({ "expression": "true" });
    let policy = "/1.0/lake/tables/system.access.audit/row-filter";
    refused(
        "setRowFilter",
        srv.call(&admin(), reqwest::Method::PUT, policy, Some(filter))
            .await,
    );

    // Grants: only system_catalog.grantable.
    let who = format!("reader-{}", unique());
    for p in ["CREATE SCHEMA", "MODIFY", "MANAGE"] {
        let (s, v) = srv
            .change(&admin(), ("catalog", "system"), &who, (&[p], &[]))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{p}: {v}");
    }
    srv.grant(
        &admin(),
        ("catalog", "system"),
        &who,
        &["USE CATALOG", "EXTERNAL USE SCHEMA"],
    )
    .await;
}

// covers("AC-SYS-03")
#[tokio::test]
async fn the_names_system_are_reserved() {
    let srv = Server::start().await;
    let (s, v) = srv
        .post(
            &admin(),
            "/2.1/unity-catalog/catalogs",
            json!({ "name": "system" }),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error_code"], "ALREADY_EXISTS");
    for token in ["dev:system", "devjob:system"] {
        let (s, v) = srv.get(token, "/1.0/lake/me").await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{token}: {v}");
    }
    let (s, v) = srv
        .change(
            &admin(),
            ("catalog", "system"),
            "system",
            (&["BROWSE"], &[]),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::BAD_REQUEST,
        "the reserved principal is no grantee: {v}"
    );
}

async fn audit_table(srv: &Server) -> Value {
    let (s, v) = srv.get(&admin(), "/1.0/lake/system-tables").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let tables = v["tables"].as_array().unwrap();
    let every = lake_metastore::domain::system_tables::SYSTEM_TABLES.len();
    assert_eq!(tables.len(), every);
    tables
        .iter()
        .find(|t| t["full_name"] == "system.access.audit")
        .unwrap()
        .clone()
}

/// Poll until the access.audit export has a pending job (the export waits
/// until rows are 30 s old).
async fn pending_export(srv: &Server) -> String {
    for _ in 0..120 {
        let t = audit_table(srv).await;
        if t["last_job"]["status"] == "pending" {
            return t["last_job"]["id"].as_str().unwrap().to_string();
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("no system_export job was queued");
}

/// An access.audit batch: 1 to 1000 typed rows, none of the system principal.
fn check_audit_rows(rows_json: &str) {
    let rows: Vec<Value> = serde_json::from_str(rows_json).unwrap();
    assert!(!rows.is_empty() && rows.len() <= 1000);
    for row in &rows {
        assert_eq!(row.as_object().unwrap().len(), 16, "{row}");
        assert_ne!(row["principal"], "system");
        assert!(
            row["status_code"].is_i64() && row["internal"].is_boolean(),
            "{row}"
        );
        assert!(row["event_id"].is_string());
        assert!(row["request_params"].is_null() || row["request_params"].is_string());
    }
}

#[tokio::test]
async fn an_export_job_ships_audit_rows_and_moves_the_cursor() {
    let pki = Pki::new();
    let cn = format!("sys-{}", unique());
    let srv = Server::start_with(Options {
        agent_tls: Some(pki.server_files()),
        lease_secs: Some(60),
        system_export_secs: Some(1),
        managed_agents: vec![cn.clone()],
    })
    .await;
    let t = audit_table(&srv).await;
    let columns: Vec<&str> = t["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(columns.len(), 16);
    assert_eq!(t["key_columns"], json!(["event_id"]));

    let id = pending_export(&srv).await;
    let mut agent = FakeAgent::connect(srv.agent_port, &pki, &cn).await;
    agent.claim(&id).await;
    let claim = agent.claim_result().await;
    assert!(claim.granted, "{claim:?}");
    let spec = claim.spec.unwrap();
    assert_eq!(
        (
            spec.kind.as_str(),
            spec.run_as.as_str(),
            spec.catalog.as_str()
        ),
        ("system_export", "system", "system")
    );
    let export = spec.system_export.unwrap();
    assert_eq!(export.table, "access.audit");
    check_audit_rows(&export.rows_json);

    agent
        .send(In::Complete(CompleteJob {
            job_id: id.clone(),
            result_json: "{}".into(),
            // 0 = an agent from before attempts were reported (agent.proto).
            attempt: 0,
        }))
        .await;
    // Completion moves the cursor in the job's own transaction.
    let before = t["last_exported_at"].as_i64().unwrap_or(0);
    for _ in 0..50 {
        let t = audit_table(&srv).await;
        if t["last_exported_at"].as_i64().unwrap_or(0) > before {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("the export's completion did not move the cursor");
}
