//! AC-CRED-01 from the outside: credentials the metastore vends through
//! Iceberg REST loadTable work for that table's location only and expire
//! within one hour.

use anyhow::Result;
use lake_e2e::clients::s3::{Client, xml_first};
use lake_e2e::clients::sigv4::Creds;
use lake_e2e::harness::{Sandbox, Stack, unique};
use serde_json::Value;

const USER: &str = "e2e_external";

/// Storage config from a loadTable result: `storage-credentials[0].config`
/// when present, else the top-level `config`.
fn storage_config(load: &Value) -> serde_json::Map<String, Value> {
    let mut cfg = load["config"].as_object().cloned().unwrap_or_default();
    if let Some(sc) = load["storage-credentials"]
        .as_array()
        .and_then(|a| a.first())
    {
        cfg.extend(sc["config"].as_object().cloned().unwrap_or_default());
    }
    cfg
}

fn s(cfg: &serde_json::Map<String, Value>, key: &str) -> String {
    cfg.get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("loadTable config lacks {key}: {cfg:?}"))
        .to_string()
}

/// `s3://bucket/a/b/` -> `a/b`
fn prefix_of(location: &str, bucket: &str) -> String {
    location
        .trim_start_matches(&format!("s3://{bucket}/"))
        .trim_end_matches('/')
        .to_string()
}

/// Two tables in a fresh sandbox the external user may read; returns
/// (sandbox, first table, second table).
async fn two_tables(stack: &Stack) -> Result<(Sandbox, String, String)> {
    // External use needs EXTERNAL USE SCHEMA (granted by the catalog owner, the admin).
    let sb = stack.sandbox(USER, &["EXTERNAL USE SCHEMA"]).await?;
    let (t1, t2) = (unique("t"), unique("t"));
    let mut w = stack.worker(&sb.catalog, USER)?;
    for t in [&t1, &t2] {
        let fq = format!("lake.{}.{t}", sb.schema);
        w = w
            .sql(&format!("CREATE TABLE {fq} (id INTEGER)"))
            .sql(&format!("INSERT INTO {fq} VALUES (1)"));
    }
    w.run()?.expect_ok();
    Ok((sb, t1, t2))
}

/// An S3 client holding the credentials vended in `load`, after checking the
/// endpoint (R-02) and that they expire within one hour.
fn vended_client(stack: &Stack, load: &Value, before: i64) -> Client {
    let cfg = storage_config(load);
    let endpoint = s(&cfg, "s3.endpoint");
    assert_eq!(
        endpoint.trim_end_matches('/'),
        stack.storage.env.s3_endpoint(),
        "R-02: endpoint from loadTable"
    );
    let creds = Creds {
        access_key: s(&cfg, "s3.access-key-id"),
        secret_key: s(&cfg, "s3.secret-access-key"),
        session_token: Some(s(&cfg, "s3.session-token")),
    };
    let exp_ms: i64 = s(&cfg, "s3.session-token-expires-at-ms")
        .parse()
        .unwrap_or_default();
    let ttl_ms = exp_ms - before;
    assert!(
        ttl_ms > 0 && ttl_ms <= 3_600_000 + 30_000,
        "TTL {ttl_ms} ms exceeds one hour"
    );
    Client::new(&endpoint, &stack.storage.env.region(), creds)
}

/// Own table: list and read its metadata file.
async fn own_table_is_readable(scoped: &Client, bucket: &str, load: &Value) -> Result<()> {
    let location = s_of(load, "/metadata/location");
    assert!(
        // ADR-038 default: new catalogs live under their account.
        location.starts_with(&format!("s3://{bucket}/accounts/"))
            && location.contains("/catalogs/"),
        "managed location layout: {location}"
    );
    let meta_key = prefix_of(&s_of(load, "/metadata-location"), bucket);
    let get = scoped.get_object(bucket, &meta_key).await?;
    assert!(get.ok(), "read own metadata: {} {}", get.status, get.text());
    let own = prefix_of(&location, bucket);
    let list = scoped.list_objects(bucket, &format!("{own}/")).await?;
    assert!(list.ok(), "list own table: {} {}", list.status, list.text());
    assert!(!Client::keys(&list).is_empty());
    Ok(())
}

/// Sibling table in the same schema, and the schema itself: denied.
async fn sibling_table_is_denied(scoped: &Client, bucket: &str, sibling: &Value) -> Result<()> {
    let sibling_meta = prefix_of(&s_of(sibling, "/metadata-location"), bucket);
    let p2 = prefix_of(&s_of(sibling, "/metadata/location"), bucket);
    let attempts = [
        (
            "get sibling table",
            scoped.get_object(bucket, &sibling_meta).await?,
        ),
        (
            "list sibling table",
            scoped.list_objects(bucket, &format!("{p2}/")).await?,
        ),
        (
            "put sibling table",
            scoped
                .put_object(bucket, &format!("{p2}/evil"), b"x")
                .await?,
        ),
        ("list bucket", scoped.list_objects(bucket, "").await?),
    ];
    for (what, r) in attempts {
        assert_eq!(
            r.status,
            403,
            "{what}: {} {}",
            r.status,
            xml_first(&r.text(), "Code").unwrap_or_default()
        );
    }
    Ok(())
}

fn s_of(v: &Value, pointer: &str) -> String {
    v.pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("loadTable result lacks {pointer}"))
        .to_string()
}

// covers("AC-CRED-01")
#[tokio::test]
async fn vended_credentials_cover_the_table_location_only_and_expire_within_an_hour() {
    let stack = Stack::up().unwrap();
    let bucket = stack.storage.bucket.clone();
    let (sb, t1, t2) = two_tables(&stack).await.unwrap();

    let api = stack.user(USER);
    let before = chrono::Utc::now().timestamp_millis();
    let (status, load1) = api.load_table(&sb.catalog, &sb.schema, &t1).await.unwrap();
    assert_eq!(status, 200, "{load1}");
    let (status, load2) = api.load_table(&sb.catalog, &sb.schema, &t2).await.unwrap();
    assert_eq!(status, 200, "{load2}");

    let scoped = vended_client(&stack, &load1, before);
    own_table_is_readable(&scoped, &bucket, &load1)
        .await
        .unwrap();
    sibling_table_is_denied(&scoped, &bucket, &load2)
        .await
        .unwrap();
}
