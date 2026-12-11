//! P-UC-01 client contract: ClickHouse 26.8 (the dev stack's) with the
//! `DataLakeCatalog` database engine, `catalog_type = 'rest'`, as an external
//! caller. ClickHouse sends the bearer token with the `auth_header` setting
//! and asks for vended credentials with `vended_credentials = true`.

use lake_e2e::conformance::clickhouse::DataLakeDatabase;
use lake_e2e::conformance::{SharedTable, duckdb_rows};
use lake_e2e::harness::Stack;

const USER: &str = "e2e_clickhouse";

#[tokio::test]
async fn clickhouse_lists_the_tables_of_the_catalog() {
    let stack = Stack::up().unwrap();
    let t = SharedTable::create(&stack, USER, true).await.unwrap();
    let db = DataLakeDatabase::create(&stack, &t, &t.external_token())
        .await
        .unwrap();
    let tables = db.tables().await.unwrap();
    db.drop().await.unwrap();
    assert_eq!(tables, vec![format!("{}.{}", t.schema, t.table)]);
}

/// ClickHouse 26.8 resolves the metadata file wrongly when loadTable's
/// `s3.endpoint` has no trailing slash: `TableMetadata::getMetadataLocation`
/// strips the endpoint from `http://host:port/bucket/path/`, keeps the
/// leading `/`, the prefix test against `bucket/path/...` fails, and the
/// whole `bucket/path/metadata/...` is appended to the table path (HTTP 404).
/// Master compares without the endpoint (fixed after 26.8). Verified: with
/// `s3.endpoint` ending in `/`, the same database reads the rows.
#[tokio::test]
#[ignore = "ClickHouse 26.8 DataLakeCatalog bug: metadata path doubled when the vended s3.endpoint \
            has no trailing slash; see TableMetadata::getMetadataLocation in \
            https://github.com/ClickHouse/ClickHouse/blob/26.8/src/Databases/DataLake/ICatalog.cpp \
            vs master"]
async fn clickhouse_reads_rows_duckdb_wrote_through_vended_credentials() {
    let stack = Stack::up().unwrap();
    let t = SharedTable::create(&stack, USER, true).await.unwrap();
    let db = DataLakeDatabase::create(&stack, &t, &t.external_token())
        .await
        .unwrap();
    let rows = db.select(&t).await.unwrap();
    db.drop().await.unwrap();
    assert_eq!(rows, Ok(duckdb_rows()));
}

/// The SELECT fails at loadTable: ClickHouse surfaces the catalog's 403.
async fn select_is_denied(stack: &Stack, t: &SharedTable, needle: &str) -> anyhow::Result<()> {
    let db = DataLakeDatabase::create(stack, t, &t.external_token()).await?;
    let rows = db.select(t).await?;
    db.drop().await?;
    let Err(error) = rows else {
        anyhow::bail!("an external SELECT must be denied: {rows:?}");
    };
    anyhow::ensure!(error.contains("403") && error.contains(needle), "{error}");
    Ok(())
}

// covers("AC-PERM-08")
#[tokio::test]
async fn clickhouse_without_external_use_schema_gets_no_table() {
    let stack = Stack::up().unwrap();
    let t = SharedTable::create(&stack, USER, false).await.unwrap();
    select_is_denied(&stack, &t, "EXTERNAL USE SCHEMA")
        .await
        .unwrap();
}

// covers("AC-CRED-02")
#[tokio::test]
async fn clickhouse_gets_no_credentials_for_a_table_with_a_row_filter() {
    let stack = Stack::up().unwrap();
    let t = SharedTable::create(&stack, USER, true).await.unwrap();
    t.add_row_filter(&stack).await.unwrap();
    select_is_denied(&stack, &t, "row filter or column mask")
        .await
        .unwrap();
}
