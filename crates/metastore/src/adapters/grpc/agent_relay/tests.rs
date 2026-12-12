use std::collections::HashMap;

use iceberg::TableCreation;
use iceberg::spec::{NestedField, PrimitiveType, Schema, TableMetadataBuilder, Type};
use serde_json::json;

use super::*;

/// What `createTable` writes: initial table metadata from the iceberg crate.
fn created_metadata() -> Vec<u8> {
    let schema = Schema::builder()
        .with_fields(vec![
            NestedField::required(1, "id", Type::Primitive(PrimitiveType::Int)).into(),
        ])
        .build()
        .unwrap();
    let creation = TableCreation::builder()
        .name("t".to_string())
        .location("s3://lake/metastore/a/b/t".to_string())
        .schema(schema)
        .properties(HashMap::new())
        .build();
    let metadata = TableMetadataBuilder::from_table_creation(creation)
        .unwrap()
        .build()
        .unwrap()
        .metadata;
    serde_json::to_vec(&metadata).unwrap()
}

/// What a commit writes after an append: snapshot ids, a manifest-list path
/// and record counts in the summary, no file-level content.
fn committed_metadata() -> Vec<u8> {
    let mut value: Value = serde_json::from_slice(&created_metadata()).unwrap();
    value["current-snapshot-id"] = json!(7);
    value["snapshots"] = json!([{
        "snapshot-id": 7,
        "sequence-number": 1,
        "timestamp-ms": 1_700_000_000_000_i64,
        "manifest-list": "s3://lake/metastore/a/b/t/metadata/snap-7.avro",
        "summary": { "operation": "append", "added-records": "2", "total-records": "2" },
        "schema-id": 0
    }]);
    serde_json::to_vec(&value).unwrap()
}

/// A connected fake agent that answers every request with `answer`.
fn agent(
    relay: &Arc<AgentRelay>,
    answer: fn(&AgentRelay, Out) -> Option<()>,
) -> Arc<Mutex<Vec<Out>>> {
    let (tx, mut rx) = mpsc::channel(8);
    relay.register("agent-1", tx);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (relay, log) = (relay.clone(), seen.clone());
    tokio::spawn(async move {
        while let Some(Ok(message)) = rx.recv().await {
            let body = message.body.unwrap();
            log.lock().unwrap().push(body.clone());
            answer(&relay, body);
        }
    });
    seen
}

fn succeed(relay: &AgentRelay, body: Out) -> Option<()> {
    match body {
        Out::WriteMetadata(w) => relay.on_written(MetadataWritten {
            request_id: w.request_id,
            error: String::new(),
        }),
        Out::ReadMetadata(r) => relay.on_read(MetadataRead {
            request_id: r.request_id,
            content: b"{}".to_vec(),
            error: String::new(),
        }),
        _ => return None,
    }
    Some(())
}

fn silent(_: &AgentRelay, _: Out) -> Option<()> {
    None
}

use std::sync::Arc;

#[tokio::test]
async fn no_connected_agent_is_an_internal_error() {
    let relay = AgentRelay::new(Duration::from_secs(1));
    let err = relay
        .write(
            Tenant::dev(),
            "s3://lake/x/metadata/1.metadata.json",
            created_metadata(),
        )
        .await;
    assert!(matches!(err, Err(AppError::Internal(_))));
}

// covers("AC-BOUND-01")
#[tokio::test]
async fn relays_only_iceberg_table_metadata_without_statistics() {
    let relay = Arc::new(AgentRelay::new(Duration::from_secs(5)));
    let seen = agent(&relay, succeed);
    let location = "s3://lake/metastore/a/b/t/metadata/00001.metadata.json";
    relay
        .write(Tenant::dev(), location, created_metadata())
        .await
        .unwrap();
    relay
        .write(Tenant::dev(), location, committed_metadata())
        .await
        .unwrap();
    assert_eq!(
        relay.read(Tenant::dev(), location).await.unwrap(),
        b"{}".to_vec()
    );

    let relayed = seen.lock().unwrap().clone();
    assert_eq!(relayed.len(), 3);
    for body in relayed {
        if let Out::WriteMetadata(w) = body {
            assert_eq!(w.location, location);
            assert!(is_m1_metadata(&w.content));
            let text = String::from_utf8(w.content).unwrap();
            for m2 in ["bounds", "value_counts", "column_sizes", "data_file"] {
                assert!(!text.contains(m2), "M2 key {m2} relayed");
            }
        }
    }
}

#[tokio::test]
async fn refuses_manifests_and_statistics_before_sending() {
    let relay = Arc::new(AgentRelay::new(Duration::from_secs(5)));
    let seen = agent(&relay, succeed);
    let mut with_stats: Value = serde_json::from_slice(&committed_metadata()).unwrap();
    with_stats["snapshots"][0]["lower_bounds"] = json!({"1": "AQ=="});
    let manifest = json!({"status": 1, "data_file": {"file_path": "s3://lake/x.parquet"}});
    for content in [
        serde_json::to_vec(&with_stats).unwrap(),
        serde_json::to_vec(&manifest).unwrap(),
        b"Obj\x01avro".to_vec(),
    ] {
        let refused = relay
            .write(Tenant::dev(), "s3://lake/x/m.json", content)
            .await;
        assert!(matches!(refused, Err(AppError::Internal(_))));
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_silent_agent_times_out_and_a_closed_one_is_skipped() {
    let relay = Arc::new(AgentRelay::new(Duration::from_millis(200)));
    let _seen = agent(&relay, silent);
    let late = relay
        .write(
            Tenant::dev(),
            "s3://lake/x/1.metadata.json",
            created_metadata(),
        )
        .await;
    assert!(matches!(late, Err(AppError::Internal(_))));
    assert!(lock(&relay.pending).is_empty());

    let (tx, rx) = mpsc::channel(1);
    let slot = relay.register("agent-gone", tx);
    drop(rx);
    let seen = agent(&relay, succeed);
    relay
        .write(
            Tenant::dev(),
            "s3://lake/x/2.metadata.json",
            created_metadata(),
        )
        .await
        .unwrap();
    assert_eq!(seen.lock().unwrap().len(), 1);
    relay.unregister(slot);
}
