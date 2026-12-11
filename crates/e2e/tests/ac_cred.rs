//! AC-CRED-01 from the outside: credentials the metastore vends through
//! Iceberg REST loadTable work for that table's location only and expire
//! within one hour.

use lake_e2e::clients::s3::{Client, xml_first};
use lake_e2e::clients::sigv4::Creds;
use lake_e2e::harness::{Stack, unique};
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

// covers("AC-CRED-01")
#[tokio::test]
async fn vended_credentials_cover_the_table_location_only_and_expire_within_an_hour() {
    let stack = Stack::up().unwrap();
    let bucket = stack.storage.bucket.clone();
    // External use needs EXTERNAL USE SCHEMA (granted by the catalog owner, the admin).
    let sb = stack.sandbox(USER, &["EXTERNAL USE SCHEMA"]).await.unwrap();
    let (t1, t2) = (unique("t"), unique("t"));
    let mut w = stack.worker(&sb.catalog, USER).unwrap();
    for t in [&t1, &t2] {
        let fq = format!("lake.{}.{t}", sb.schema);
        w = w
            .sql(&format!("CREATE TABLE {fq} (id INTEGER)"))
            .sql(&format!("INSERT INTO {fq} VALUES (1)"));
    }
    w.run().unwrap().expect_ok();

    let api = stack.user(USER);
    let before = chrono::Utc::now();
    let (status, load1) = api.load_table(&sb.catalog, &sb.schema, &t1).await.unwrap();
    assert_eq!(status, 200, "{load1}");
    let (status, load2) = api.load_table(&sb.catalog, &sb.schema, &t2).await.unwrap();
    assert_eq!(status, 200, "{load2}");

    let cfg = storage_config(&load1);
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
        .expect("expiry in epoch ms");
    let ttl_ms = exp_ms - before.timestamp_millis();
    assert!(
        ttl_ms > 0 && ttl_ms <= 3_600_000 + 30_000,
        "TTL {ttl_ms} ms exceeds one hour"
    );
    let scoped = Client::new(&endpoint, &stack.storage.env.region(), creds);

    let loc1 = load1["metadata"]["location"].as_str().expect("t1 location");
    let loc2 = load2["metadata"]["location"].as_str().expect("t2 location");
    let (p1, p2) = (prefix_of(loc1, &bucket), prefix_of(loc2, &bucket));
    assert!(
        loc1.starts_with(&format!("s3://{bucket}/metastore/")),
        "managed location layout: {loc1}"
    );

    // Own table: list and read its metadata file.
    let meta_key = prefix_of(
        load1["metadata-location"]
            .as_str()
            .expect("metadata-location"),
        &bucket,
    );
    let get = scoped.get_object(&bucket, &meta_key).await.unwrap();
    assert!(get.ok(), "read own metadata: {} {}", get.status, get.text());
    let list = scoped
        .list_objects(&bucket, &format!("{p1}/"))
        .await
        .unwrap();
    assert!(list.ok(), "list own table: {} {}", list.status, list.text());
    assert!(!Client::keys(&list).is_empty());

    // Sibling table in the same schema, and the schema itself: denied.
    let sibling_meta = prefix_of(load2["metadata-location"].as_str().unwrap(), &bucket);
    for (what, r) in [
        (
            "get sibling table",
            scoped.get_object(&bucket, &sibling_meta).await.unwrap(),
        ),
        (
            "list sibling table",
            scoped
                .list_objects(&bucket, &format!("{p2}/"))
                .await
                .unwrap(),
        ),
        (
            "put sibling table",
            scoped
                .put_object(&bucket, &format!("{p2}/evil"), b"x")
                .await
                .unwrap(),
        ),
        (
            "list bucket",
            scoped.list_objects(&bucket, "").await.unwrap(),
        ),
    ] {
        assert_eq!(
            r.status,
            403,
            "{what}: {} {}",
            r.status,
            xml_first(&r.text(), "Code").unwrap_or_default()
        );
    }
}
