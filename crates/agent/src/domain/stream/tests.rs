use super::sql::*;
use super::*;
use crate::domain::feed::LakeTable;

fn spec() -> StreamIngest {
    StreamIngest {
        connection: "rp".into(),
        options: [
            ("bootstrap_servers", "127.0.0.1:19092, b2:9092"),
            ("connection_id", "0b1c2d3e-0000-4000-8000-000000000001"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect(),
        topics: vec!["orders".into()],
        target_table: "lake1.bronze.orders".into(),
        format: "json".into(),
        starting_offsets: "earliest".into(),
        max_records: 100,
    }
}

fn key(p: i32) -> PartitionKey {
    PartitionKey::new("orders", p)
}

#[test]
fn specs_are_checked() {
    let c = spec().checked().unwrap();
    assert_eq!(c.settings.bootstrap, vec!["127.0.0.1:19092", "b2:9092"]);
    assert_eq!((c.format, c.start), (Format::Json, Start::Earliest));
    assert!(c.settings.sasl.is_none());
    let mut bad = spec();
    bad.topics = vec!["no such/topic".into()];
    assert!(bad.checked().is_err());
    let mut bad = spec();
    bad.max_records = 0;
    assert!(bad.checked().is_err());
    let mut bad = spec();
    bad.format = "avro".into();
    assert!(bad.checked().is_err());
    let mut bad = spec();
    bad.options.remove(CONNECTION_ID);
    assert!(bad.checked().is_err(), "the secret namespace is needed");
}

#[test]
fn sasl_settings_need_a_mechanism_and_a_user() {
    let mut s = spec();
    s.options
        .insert("security_protocol".into(), "SASL_SSL".into());
    assert!(s.checked().is_err());
    s.options
        .insert("sasl_mechanism".into(), "SCRAM-SHA-256".into());
    s.options.insert("username".into(), "ingest".into());
    let c = s.checked().unwrap();
    assert!(c.settings.protocol.tls() && c.settings.protocol.sasl());
    assert_eq!(
        c.settings.sasl,
        Some((Mechanism::ScramSha256, "ingest".to_string()))
    );
    assert!(!format!("{:?}", BrokerPassword::new("pw-secret")).contains("pw-secret"));
}

#[test]
fn partitions_resume_after_the_tables_cursor() {
    // The table holds up to offset 41: the next run starts at 42.
    let p = plan_partition(key(0), Some(42), (0, 50), Start::Earliest);
    assert_eq!((p.from, p.to, p.lost, p.fresh), (42, 50, 0, false));
    // Nothing new: an empty range.
    let p = plan_partition(key(0), Some(50), (0, 50), Start::Earliest);
    assert_eq!(p.from, p.to);
    // An empty table starts at earliest or at the high watermark.
    let p = plan_partition(key(1), None, (5, 9), Start::Earliest);
    assert_eq!((p.from, p.to, p.fresh), (5, 9, true));
    let p = plan_partition(key(1), None, (5, 9), Start::Latest);
    assert_eq!((p.from, p.to), (9, 9));
    // Retention removed offsets the table never got: they are reported.
    let p = plan_partition(key(2), Some(3), (10, 20), Start::Earliest);
    assert_eq!((p.from, p.lost), (10, 7));
    // A cursor past the watermark reads nothing.
    let p = plan_partition(key(2), Some(30), (10, 20), Start::Earliest);
    assert_eq!((p.from, p.to), (20, 20));
}

#[test]
fn cursors_take_the_larger_of_rows_and_property() {
    let props: BTreeMap<String, String> = [
        ("row-offset:orders:0", "41"),
        ("noddle.stream.next.orders.0", "40"),
        ("noddle.stream.next.orders.1", "9"),
        ("row-offset:my.topic:3", "7"),
        ("noddle.other", "x"),
        ("row-offset:bad", "1"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let c = cursors(&props);
    assert_eq!(c[&key(0)], 42);
    assert_eq!(c[&key(1)], 9);
    assert_eq!(c[&PartitionKey::new("my.topic", 3)], 8);
    assert_eq!(c.len(), 3);
}

fn table() -> LakeTable {
    LakeTable::parse("lake1.bronze.orders", "lake1").unwrap()
}

#[test]
fn ddl_and_describe_use_the_bronze_columns() {
    let ddl = create_statement("lake", &table(), Format::Raw);
    assert_eq!(
        ddl,
        "CREATE TABLE IF NOT EXISTS \"lake\".\"bronze\".\"orders\" (\"_topic\" VARCHAR, \
         \"_partition\" INTEGER, \"_offset\" BIGINT, \"_timestamp\" TIMESTAMPTZ, \"_key\" BLOB, \"value\" BLOB)"
    );
    let d = describe_statements("lake", &table());
    assert!(d[1].contains("iceberg_table_properties('lake.bronze.orders')"));
    assert!(d[1].contains("max(\"_offset\")"));
    let described: Vec<(String, String)> = BRONZE_COLUMNS
        .iter()
        .zip([
            "VARCHAR",
            "INTEGER",
            "BIGINT",
            "TIMESTAMP WITH TIME ZONE",
            "VARCHAR",
            "VARCHAR",
        ])
        .map(|(c, t)| (c.to_string(), t.to_string()))
        .collect();
    assert!(check_columns(&described, Format::Json).is_ok());
    assert!(check_columns(&described, Format::Raw).is_err());
    assert!(check_columns(&described[..5], Format::Json).is_err());
}

fn record(offset: i64, value: &[u8]) -> StreamRecord {
    StreamRecord {
        offset,
        timestamp_ms: 1_765_000_000_123,
        key: None,
        value: Some(value.to_vec()),
    }
}

#[test]
fn appends_guard_offsets_and_record_the_next_ones() {
    let mut batches = BTreeMap::new();
    batches.insert(
        key(0),
        vec![record(7, b"{\"a\":\"it's\"}"), record(8, b"\xff\0")],
    );
    let next: BTreeMap<_, _> = [(key(0), 9), (key(1), 4)].into_iter().collect();
    let s = append_statements("lake", &table(), Format::Json, &batches, &next);
    assert_eq!(s.len(), 2);
    assert!(s[0].starts_with("INSERT INTO \"lake\".\"bronze\".\"orders\""));
    assert!(
        s[0].contains(
            "('orders', 0, 7, '2025-12-06 05:46:40.123000+00', NULL, '{\"a\":\"it''s\"}')"
        )
    );
    assert!(
        s[0].contains("'\u{FFFD}\u{FFFD}'"),
        "invalid UTF-8 and NUL as U+FFFD"
    );
    assert!(s[0].contains("t.\"_offset\" >= v.\"_offset\""));
    assert_eq!(
        s[1],
        "SELECT * FROM set_iceberg_table_properties('lake.bronze.orders', \
         {'noddle.stream.next.orders.0': '9', 'noddle.stream.next.orders.1': '4'})"
    );
    let raw = append_statements("lake", &table(), Format::Raw, &batches, &BTreeMap::new());
    assert_eq!(raw.len(), 1);
    assert!(raw[0].contains("from_hex('ff00')"));
    assert!(raw[0].contains("CAST(v.\"value\" AS BLOB)"));
}

#[test]
fn big_batches_split_into_several_inserts() {
    let mut batches = BTreeMap::new();
    batches.insert(key(0), (0..1_200).map(|o| record(o, b"x")).collect());
    let s = append_statements("lake", &table(), Format::Json, &batches, &BTreeMap::new());
    assert_eq!(s.len(), 3);
    assert!(s.iter().all(|q| q.starts_with("INSERT")));
}
