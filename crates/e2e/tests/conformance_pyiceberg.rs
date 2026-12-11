//! P-UC-01 client contract: PyIceberg (pinned in `conformance::pyiceberg`)
//! against the Iceberg REST catalog as an external caller. Skips, with a
//! printed reason, when uv is not installed.

use lake_e2e::conformance::pyiceberg::PyIceberg;
use lake_e2e::conformance::{SharedTable, duckdb_rows};
use lake_e2e::harness::Stack;
use serde_json::json;

const USER: &str = "e2e_pyiceberg";

#[tokio::test]
async fn pyiceberg_lists_and_reads_rows_duckdb_wrote() {
    let stack = Stack::up().unwrap();
    let Some(client) = PyIceberg::detect(&stack) else {
        return;
    };
    let t = SharedTable::create(&stack, USER, true).await.unwrap();
    let out = client
        .run("read", &t.external_token(), &t, None)
        .unwrap()
        .expect_ok();
    assert_eq!(out["namespaces"], json!([t.schema]));
    assert_eq!(out["tables"], json!([t.table]));
    assert_eq!(out["rows"], duckdb_rows());
}

#[tokio::test]
async fn pyiceberg_appends_and_duckdb_reads_them_back() {
    let stack = Stack::up().unwrap();
    let Some(client) = PyIceberg::detect(&stack) else {
        return;
    };
    let t = SharedTable::create(&stack, USER, true).await.unwrap();
    let rows = json!([{"id": 4, "v": "from-pyiceberg"}]);
    client
        .run("append", &t.external_token(), &t, Some(rows))
        .unwrap()
        .expect_ok();
    let mut expected = duckdb_rows();
    if let Some(all) = expected.as_array_mut() {
        all.push(json!({"id": 4, "v": "from-pyiceberg"}));
    }
    assert_eq!(t.rows_by_duckdb(&stack).unwrap(), expected);
}

// covers("AC-PERM-08")
#[tokio::test]
async fn pyiceberg_without_external_use_schema_gets_no_table() {
    let stack = Stack::up().unwrap();
    let Some(client) = PyIceberg::detect(&stack) else {
        return;
    };
    // The caller owns the table and holds SELECT and MODIFY, but not EXTERNAL USE SCHEMA.
    let t = SharedTable::create(&stack, USER, false).await.unwrap();
    client
        .run("read", &t.external_token(), &t, None)
        .unwrap()
        .expect_denied("EXTERNAL USE SCHEMA");
}

// covers("AC-CRED-02")
#[tokio::test]
async fn pyiceberg_gets_no_credentials_for_a_table_with_a_row_filter() {
    let stack = Stack::up().unwrap();
    let Some(client) = PyIceberg::detect(&stack) else {
        return;
    };
    let t = SharedTable::create(&stack, USER, true).await.unwrap();
    t.add_row_filter(&stack).await.unwrap();
    client
        .run("read", &t.external_token(), &t, None)
        .unwrap()
        .expect_denied("row filter or column mask");
}
