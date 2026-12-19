//! The AI platform over the fakes (phase 10): seeding and the recording
//! drivers, the creator's checks, the hosting refusal, vector indexes and
//! their sync jobs and feature tables (usage and the gateway channel are in
//! `ai_channel`).

use std::collections::BTreeMap;

use chrono::Utc;
use iceberg::spec::{NestedField, PrimitiveType, Schema as IcebergSchema, Type};
use uuid::Uuid;

use super::super::ai::sync::VectorSyncSpec;
use super::super::ai::{CreateFeatureTable, CreateVectorIndex};
use super::super::authz::all_operations;
use super::ai_channel::{caller, record_principal};
use super::fakes::{Harness, harness};
use super::recording::{assert_declared, without_gate};
use super::{create_table, ext, int, ns, seed};
use crate::domain::ai::config::{ExternalModel, ServedEntity};
use crate::domain::ai::index::FeatureColumn;
use crate::domain::ai::{IndexStatus, NO_HOSTING, ServingConfig, Task};
use crate::domain::{JobKind, JobStatus};
use lake_catalog::domain::objects::ConnectionType;
use lake_catalog::domain::securable::Audit;
use lake_catalog::domain::{ObjectSpec, Parent, UcObject};
use lake_kernel::application::AppError;
use lake_kernel::domain::Principal;
use lake_kernel::domain::tuple::user;

type Outcome = Option<Result<(), AppError>>;

/// An external chat model behind connection `connection`.
pub fn external(connection: &str, task: Task) -> ServingConfig {
    ServingConfig {
        served_entities: vec![ServedEntity {
            name: "main".into(),
            entity_name: Some(connection.into()),
            entity_version: None,
            external_model: Some(ExternalModel {
                connection: None,
                provider_model: "gpt-x".into(),
                task,
            }),
            compute_size: None,
            scale_to_zero: false,
            entity_type: None,
        }],
        traffic: vec![],
        rate_limits: vec![],
        usage_tracking: true,
        payload_logging: false,
        guardrails: None,
        fallback: vec![],
        inference_table: None,
    }
}

fn uc_object(h: &Harness, name: &str, schema: Option<(Uuid, Uuid)>, spec: ObjectSpec) -> Uuid {
    let mut mem = h.mem.lock().unwrap();
    let metastore_id = mem.metastore.as_ref().unwrap().id;
    let id = Uuid::new_v4();
    mem.phase9.objects.push(UcObject {
        id,
        parent: Parent {
            metastore_id,
            catalog_id: schema.map(|s| s.0),
            schema_id: schema.map(|s| s.1),
            catalog_name: schema.map(|_| "c".to_string()),
            schema_name: schema.map(|_| "s".to_string()),
        },
        name: name.into(),
        comment: None,
        owner_subject: user("admin"),
        spec,
        audit: Audit::new("admin", Utc::now()),
    });
    id
}

fn connection(h: &Harness, name: &str, connection_type: ConnectionType) {
    let options = BTreeMap::from([("base_url".to_string(), "http://provider.invalid/v1".into())]);
    let spec = ObjectSpec::Connection {
        connection_type,
        options,
    };
    uc_object(h, name, None, spec);
}

/// Registered model c.s.m (no version is hosted, ADR-026).
fn model(h: &Harness) {
    let ids = {
        let mem = h.mem.lock().unwrap();
        (mem.catalogs[0].id, mem.schemas[0].id)
    };
    let spec = ObjectSpec::RegisteredModel {
        storage_location: "s3://bucket/m".into(),
        aliases: BTreeMap::new(),
    };
    uc_object(h, "m", Some(ids), spec);
}

/// Table c.s.docs (id, body) at snapshot 7: the vector indexes' source.
async fn docs_table(h: &Harness) {
    let mut req = create_table("docs");
    req.schema = IcebergSchema::builder()
        .with_fields(vec![
            NestedField::required(1, "id", Type::Primitive(PrimitiveType::Long)).into(),
            NestedField::optional(2, "body", Type::Primitive(PrimitiveType::String)).into(),
        ])
        .build()
        .unwrap();
    h.services
        .iceberg
        .create_table(&int("admin"), &ns(), req, false)
        .await
        .unwrap();
    let mut mem = h.mem.lock().unwrap();
    let t = mem.tables.iter_mut().find(|t| t.name == "docs").unwrap();
    t.metadata.as_mut().unwrap()["current-snapshot-id"] = serde_json::json!(7);
}

pub(super) fn index_req(name: &str, endpoint: &str) -> CreateVectorIndex {
    CreateVectorIndex {
        name: name.into(),
        endpoint_name: endpoint.into(),
        source_table: "c.s.docs".into(),
        primary_key: "id".into(),
        embedding_source_column: "body".into(),
        embedding_endpoint: Some("embed".into()),
        ..Default::default()
    }
}

fn feature_req(name: &str) -> CreateFeatureTable {
    CreateFeatureTable {
        full_name: name.into(),
        primary_keys: vec!["id".into()],
        timestamp_key: Some("ts".into()),
        columns: vec![
            FeatureColumn {
                name: "id".into(),
                column_type: "bigint".into(),
            },
            FeatureColumn {
                name: "ts".into(),
                column_type: "timestamp".into(),
            },
            FeatureColumn {
                name: "score".into(),
                column_type: "double".into(),
            },
        ],
        comment: None,
    }
}

/// Connections `openai` (OPENAI_COMPATIBLE) and `web` (HTTP), model c.s.m,
/// endpoints `chat`, `embed` and `spare`, vector endpoints `vs` and
/// `vs-spare`, indexes c.s.docs_idx and c.s.docs_idx2, feature table c.s.f.
pub async fn seed_ai(h: &Harness) {
    connection(h, "openai", ConnectionType::OpenaiCompatible);
    connection(h, "web", ConnectionType::Http);
    model(h);
    docs_table(h).await;
    let (admin, s) = (int("admin"), &h.services.ai);
    for (name, task) in [
        ("chat", Task::Chat),
        ("embed", Task::Embeddings),
        ("spare", Task::Chat),
    ] {
        s.create_endpoint(&admin, name, external("openai", task))
            .await
            .unwrap();
    }
    for name in ["vs", "vs-spare"] {
        s.create_vector_endpoint(&admin, name).await.unwrap();
    }
    for name in ["c.s.docs_idx", "c.s.docs_idx2"] {
        s.create_index(&admin, index_req(name, "vs")).await.unwrap();
    }
    s.create_feature_table(&admin, feature_req("c.s.f"))
        .await
        .unwrap(); // The creator's explain questions are seeding, not what tests ask.
    h.authz.explained.lock().unwrap().clear();
}

pub async fn drive_ai(h: &Harness, op: &str, p: &Principal) -> Outcome {
    match drive_serving(h, op, p).await {
        Some(outcome) => Some(outcome),
        None => drive_vectors(h, op, p).await,
    }
}

async fn drive_serving(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.ai;
    let chat = || external("openai", Task::Chat);
    Some(match op {
        "listServingEndpoints" => s.list_endpoints(p).await.map(drop),
        "createServingEndpoint" => s.create_endpoint(p, "ep-9", chat()).await.map(drop),
        "getServingEndpoint" => s.get_endpoint(p, "chat").await.map(drop),
        "updateServingEndpointConfig" => s.update_endpoint(p, "chat", chat()).await.map(drop),
        "deleteServingEndpoint" => s.delete_endpoint(p, "spare").await,
        "getServingEndpointUsage" => s.endpoint_usage(p, "chat", (None, None)).await.map(drop),
        "listFeatureTables" => s.list_feature_tables(p).await.map(drop),
        "createFeatureTable" => s
            .create_feature_table(p, feature_req("c.s.f9"))
            .await
            .map(drop),
        _ => return None,
    })
}

async fn drive_vectors(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.ai;
    Some(match op {
        "listVectorSearchEndpoints" => s.list_vector_endpoints(p).await.map(drop),
        "createVectorSearchEndpoint" => s.create_vector_endpoint(p, "vs-9").await.map(drop),
        "deleteVectorSearchEndpoint" => s.delete_vector_endpoint(p, "vs-spare").await,
        "createVectorIndex" => s
            .create_index(p, index_req("c.s.idx9", "vs"))
            .await
            .map(drop),
        "listVectorIndexes" => s.list_indexes(p, Some("vs")).await.map(drop),
        "getVectorIndex" => s.get_index(p, "c.s.docs_idx").await.map(drop),
        "deleteVectorIndex" => s.delete_index(p, "c.s.docs_idx2").await,
        "syncVectorIndex" => s.sync_index(p, "c.s.docs_idx").await.map(drop),
        _ => return None,
    })
}

pub(super) async fn seeded() -> Harness {
    let h = harness();
    seed(&h).await;
    h
}

pub(super) fn deny(h: &Harness, relation: &str) {
    h.authz.denied.lock().unwrap().push(relation.into());
}

fn explained_as(h: &Harness, relation: &str) -> Vec<String> {
    let explained = h.authz.explained.lock().unwrap();
    explained
        .iter()
        .filter(|(_, c)| c.relation == relation)
        .map(|(s, _)| s.clone())
        .collect()
}

#[tokio::test]
async fn the_creator_needs_use_connection_and_an_openai_connection() {
    let h = seeded().await;
    let s = &h.services.ai;
    let err = s
        .create_endpoint(&ext("eve"), "web-ep", external("web", Task::Chat))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
    deny(&h, "can_use_connection");
    let err = s
        .create_endpoint(&ext("eve"), "ep2", external("openai", Task::Chat))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(m) if m.contains("USE CONNECTION")));
}

// covers("AC-AI-01")
#[tokio::test]
async fn updates_check_the_recorded_creator_and_models_are_not_hosted() {
    let h = seeded().await;
    let s = &h.services.ai;
    // The gateway's channel answers CAN_QUERY holders only.
    record_principal(&h, "carol");
    assert!(s.endpoint_session(caller("carol"), "chat").await.is_ok());
    deny(&h, "can_query");
    let err = s
        .endpoint_session(caller("carol"), "chat")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
    h.authz.denied.lock().unwrap().clear();
    h.authz.explained.lock().unwrap().clear();
    s.update_endpoint(&ext("bob"), "chat", external("openai", Task::Chat))
        .await
        .unwrap();
    assert_eq!(explained_as(&h, "can_use_connection"), vec![user("admin")]);
    let mut config = external("openai", Task::Chat);
    config.served_entities[0].entity_name = Some("c.s.m".into());
    config.served_entities[0].entity_version = Some("1".into());
    config.served_entities[0].external_model = None;
    h.authz.explained.lock().unwrap().clear();
    let err = s
        .update_endpoint(&ext("bob"), "chat", config)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::FailedPrecondition(m) if m == NO_HOSTING),
        "{err:?}"
    );
    assert_eq!(explained_as(&h, "can_execute"), vec![user("admin")]);
}

pub(super) fn last_sync_job(h: &Harness, index: &str) -> Uuid {
    let mem = h.mem.lock().unwrap();
    let i = mem.ai.indexes.iter().find(|i| i.name == index).unwrap();
    i.last_job_id.unwrap()
}

// covers("AC-AI-04")
#[tokio::test]
async fn an_index_syncs_through_a_vector_sync_job() {
    let h = seeded().await;
    let job = last_sync_job(&h, "c.s.docs_idx").to_string();
    let s = &h.services.scheduler;
    let claim = s.claim("agent-a", super::managed(), &job).await.unwrap();
    let spec = claim.spec.unwrap();
    assert_eq!(spec.kind, JobKind::VectorSync);
    let sync: VectorSyncSpec = spec.vector_sync.unwrap();
    assert_eq!(
        (
            sync.source_table.as_str(),
            sync.index_table.as_str(),
            sync.snapshot_id
        ),
        ("s.docs", "s.docs_idx", 7)
    );
    assert_eq!(sync.embedding_endpoint.as_deref(), Some("embed"));
    assert!(sync.data_token.is_some());
    assert!(
        s.complete("agent-a", &job, 0, r#"{"indexed_rows": 3}"#)
            .await
            .unwrap()
    );
    let view = h
        .services
        .ai
        .get_index(&ext("eve"), "c.s.docs_idx")
        .await
        .unwrap();
    assert_eq!(view.status, IndexStatus::Online);
    assert_eq!(
        (view.index.indexed_rows, view.index.last_synced_snapshot),
        (3, Some(7))
    );
}

// covers("AC-AI-04")
#[tokio::test]
async fn a_policy_protected_source_is_refused() {
    let h = seeded().await;
    h.services
        .policies
        .set_row_filter(&int("admin"), "c.s.docs", "id > 1")
        .await
        .unwrap();
    let ai = &h.services.ai;
    let err = ai
        .create_index(&ext("eve"), index_req("c.s.idx3", "vs"))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::InvalidParameter(m) if m.contains("row filter")),
        "{err:?}"
    );
    let err = ai
        .sync_index(&ext("eve"), "c.s.docs_idx")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)));
    // A sync queued before the policy can never run.
    let job = last_sync_job(&h, "c.s.docs_idx").to_string();
    let claim = h
        .services
        .scheduler
        .claim("agent-a", super::managed(), &job)
        .await
        .unwrap();
    assert!(!claim.granted);
    let mem = h.mem.lock().unwrap();
    let j = mem.jobs.iter().find(|j| j.id.to_string() == job).unwrap();
    assert_eq!(j.status, JobStatus::Failed);
}

#[tokio::test]
async fn deleting_a_vector_endpoint_drops_its_indexes_and_tables() {
    let h = seeded().await;
    let ai = &h.services.ai;
    ai.delete_vector_endpoint(&int("admin"), "vs")
        .await
        .unwrap();
    let mem = h.mem.lock().unwrap();
    assert!(mem.ai.indexes.is_empty());
    assert!(!mem.tables.iter().any(|t| t.name.starts_with("docs_idx")));
}

#[tokio::test]
async fn feature_tables_keep_their_keys() {
    let h = seeded().await;
    let ai = &h.services.ai;
    let listed = ai.list_feature_tables(&ext("eve")).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].primary_keys, vec!["id".to_string()]);
    assert_eq!(listed[0].timestamp_key.as_deref(), Some("ts"));
    let mut bad = feature_req("c.s.f2");
    bad.primary_keys = vec!["nope".into()];
    let err = ai.create_feature_table(&ext("eve"), bad).await.unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)));
    deny(&h, "can_select");
    assert!(
        ai.list_feature_tables(&ext("eve"))
            .await
            .unwrap()
            .is_empty()
    );
}

/// The recording guard (P-AUTHZ-02) for this phase's operations alone, so
/// it holds while other phases' drivers are being written.
#[tokio::test]
async fn ai_operations_make_exactly_their_declared_checks() {
    let h = seeded().await;
    let p = ext("eve");
    let ops = all_operations().filter(|(op, _)| {
        super::super::super::adapters::http::audit::OPERATION_SERVICES
            .iter()
            .any(|(o, service)| o == op && *service == "ai")
            // Phase 14's AI function defaults: tests/ai_functions.rs and
            // the recording guard drive them.
            && !op.ends_with("AiFunctionSettings")
            // Phase 17 (P17c) online feature serving: feature_serving's
            // driver and the recording guard drive them.
            && !super::feature_serving::OPERATIONS.contains(op)
    });
    let mut driven = 0;
    for (op, declared) in ops {
        h.authz.take();
        let outcome = drive_ai(&h, op, &p).await.expect("an ai driver");
        outcome.unwrap_or_else(|e| panic!("{op}: {e:?}"));
        let calls = without_gate(op, h.authz.take());
        assert_declared(op, declared, &calls);
        driven += 1;
    }
    assert_eq!(driven, 16);
}
