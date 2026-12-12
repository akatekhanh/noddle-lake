//! The AI platform against the real stack (Postgres under RLS, OpenFGA):
//! vector search endpoints and indexes (catalog tables), feature tables,
//! and the serving endpoints' refusals that need no provider.

#![cfg(test)]

mod common;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const VECTOR_ENDPOINTS: &str = "/1.0/lake/vector-search/endpoints";
const INDEXES: &str = "/1.0/lake/vector-search/indexes";

/// Table `vecs` (id, e list<double>) in `<catalog>.s`.
async fn vectors_table(srv: &Server, token: &str, catalog: &str) {
    let body = json!({
        "name": "vecs",
        "schema": { "type": "struct", "schema-id": 0, "fields": [
            { "id": 1, "name": "id", "required": true, "type": "long" },
            { "id": 2, "name": "e", "required": false, "type": {
                "type": "list", "element-id": 3, "element": "double", "element-required": false } }
        ]},
        "properties": { "format-version": "2" }
    });
    let (s, v) = srv.post(token, &tables_path(catalog, "s"), body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

fn index_body(catalog: &str, endpoint: &str, column: &str) -> Value {
    json!({
        "name": format!("{catalog}.s.idx"),
        "endpoint_name": endpoint,
        "source_table": format!("{catalog}.s.vecs"),
        "primary_key": "id",
        "embedding_source_column": column,
        "embedding_dimension": 3,
    })
}

/// The vector endpoint `name` as listVectorSearchEndpoints shows it.
async fn endpoint_of(srv: &Server, token: &str, name: &str) -> Value {
    let (s, v) = srv.get(token, VECTOR_ENDPOINTS).await;
    assert_eq!(s, StatusCode::OK);
    let endpoints = v["endpoints"].as_array().unwrap();
    endpoints
        .iter()
        .find(|e| e["name"] == name)
        .cloned()
        .unwrap()
}

#[tokio::test]
async fn vector_indexes_are_catalog_tables() {
    let srv = Server::start().await;
    let sfx = unique();
    let owner = job(&format!("aiowner-{sfx}"));
    let catalog = srv.catalog(&format!("aiowner-{sfx}"), &sfx).await;
    vectors_table(&srv, &owner, &catalog).await;
    let endpoint = format!("vs-{sfx}");
    let (s, v) = srv
        .post(&owner, VECTOR_ENDPOINTS, json!({ "name": endpoint }))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["caller_level"], "CAN_MANAGE");
    // A text column cannot hold vectors.
    let (s, v) = srv
        .post(&owner, INDEXES, index_body(&catalog, &endpoint, "id"))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) = srv
        .post(&owner, INDEXES, index_body(&catalog, &endpoint, "e"))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    // No snapshot yet: nothing to sync, the empty index is online.
    assert_eq!(v["status"], "ONLINE");
    let (s, v) = srv
        .get(&owner, &format!("{INDEXES}?endpoint_name={endpoint}"))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["indexes"].as_array().map(Vec::len), Some(1), "{v}");
    let (_, v) = srv.get(&ext(&format!("stranger-{sfx}")), INDEXES).await;
    assert!(
        v["indexes"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|i| i["source_table"] != format!("{catalog}.s.vecs").as_str()),
        "{v}"
    );
    let index = format!("{INDEXES}/{catalog}.s.idx");
    let (s, v) = srv.get(&owner, &index).await;
    assert_eq!(
        (s, v["indexed_rows"].as_i64()),
        (StatusCode::OK, Some(0)),
        "{v}"
    );
    let (s, _) = srv.get(&owner, &tables_path(&catalog, "s")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(endpoint_of(&srv, &owner, &endpoint).await["index_count"], 1);
    let (s, v) = srv.post(&owner, &format!("{index}/sync"), json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    // Another principal holds no SELECT on the index table.
    let (s, _) = srv.get(&ext(&format!("stranger-{sfx}")), &index).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = srv
        .delete(&owner, &format!("{VECTOR_ENDPOINTS}/{endpoint}"))
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let (s, _) = srv.get(&owner, &index).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn feature_tables_and_serving_refusals() {
    let srv = Server::start().await;
    let sfx = unique();
    let who = format!("aifeat-{sfx}");
    let owner = job(&who);
    let catalog = srv.catalog(&who, &sfx).await;
    let body = json!({
        "full_name": format!("{catalog}.s.feat"),
        "primary_keys": ["id"],
        "timestamp_key": "ts",
        "columns": [
            { "name": "id", "type": "bigint" },
            { "name": "ts", "type": "timestamp" },
            { "name": "score", "type": "double" }
        ]
    });
    let (s, v) = srv.post(&owner, "/1.0/lake/feature-tables", body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (s, v) = srv.get(&owner, "/1.0/lake/feature-tables").await;
    assert_eq!(s, StatusCode::OK);
    let full = format!("{catalog}.s.feat");
    let listed = v["tables"].as_array().unwrap();
    let mine = listed
        .iter()
        .find(|t| t["full_name"] == full.as_str())
        .unwrap();
    assert_eq!(mine["primary_keys"], json!(["id"]));
    let endpoint = json!({
        "name": format!("ep-{sfx}"),
        "served_entities": [{ "name": "main", "entity_name": format!("missing-{sfx}"),
            "external_model": { "provider_model": "m", "task": "chat" } }]
    });
    let (s, v) = srv
        .post(&owner, "/1.0/lake/serving-endpoints", endpoint)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    let (s, _) = srv
        .get(
            &owner,
            &format!("/1.0/lake/serving-endpoints/ep-{sfx}/usage"),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = srv.get(&owner, "/1.0/lake/serving-endpoints").await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// The scheduler's phase-10 reads (continuous indexes, ai.gateway_requests
/// cues) run as lake_scheduler under its grants and policies.
#[tokio::test]
async fn the_scheduler_reads_continuous_indexes_and_gateway_cues() {
    use lake_metastore::adapters::postgres::{PgAiFleet, PgSystemTables, connect_scheduler};
    use lake_metastore::domain::system_tables::GATEWAY_REQUESTS;
    use lake_metastore::domain::{ExportRange, SourceRows};
    use lake_metastore::ports::{AiFleet, SystemTableStore};
    let _srv = Server::start().await; // migrations applied
    let env = stack_env();
    let (_, url) = env
        .vars
        .iter()
        .find(|(k, _)| k == "LAKE_DATABASE_URL")
        .unwrap();
    let pool = connect_scheduler(url).await.unwrap();
    PgAiFleet::new(pool.clone())
        .continuous_indexes(10)
        .await
        .unwrap();
    let store = PgSystemTables::new(pool.clone(), pool);
    let account = uuid::Uuid::new_v4();
    let pending = store.pending(account, &GATEWAY_REQUESTS, 0).await.unwrap();
    assert_eq!(pending, 0);
    let recorded = store.recorded(account, &GATEWAY_REQUESTS, 0, 10).await;
    assert!(recorded.unwrap().is_empty());
    let range = ExportRange {
        table: GATEWAY_REQUESTS,
        from: 0,
        to: 10,
    };
    let rows = store.rows(uuid::Uuid::new_v4(), &range, 10).await.unwrap();
    assert_eq!(rows, SourceRows::GatewayRequests(vec![]));
}
