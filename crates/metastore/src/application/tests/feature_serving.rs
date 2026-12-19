//! Online feature serving over the fakes (phase 17, P17c): online tables,
//! feature specs, feature serving endpoints and the AI channel's
//! feature-session, and the recording driver of their operations.

use std::collections::BTreeMap;

use chrono::Utc;

use super::super::ai::{CreateFeatureSpec, CreateFeatureTable, FunctionRequest, LookupRequest};
use super::super::authz::all_operations;
use super::super::oltp::CreateOnlineTable;
use super::ai::{deny, external, seeded};
use super::ai_channel::{caller, record_principal};
use super::fakes::Harness;
use super::recording::{assert_declared, without_gate};
use super::{ext, int, set_snapshot};
use crate::domain::ai::Task;
use crate::domain::ai::config::EntityType;
use crate::domain::ai::index::FeatureColumn;
use lake_catalog::application::objects::{NewObject, SpecRequest};
use lake_catalog::domain::objects::FunctionParam;
use lake_catalog::domain::{ObjectSpec, SecurableKind};
use lake_kernel::application::AppError;
use lake_kernel::domain::Principal;

type Outcome = Option<Result<(), AppError>>;

fn column(name: &str, ty: &str) -> FeatureColumn {
    FeatureColumn {
        name: name.into(),
        column_type: ty.into(),
    }
}

/// Feature table c.s.<name> (id, spend, visits) at snapshot 9.
async fn feature_table(h: &Harness, name: &str) {
    let req = CreateFeatureTable {
        full_name: format!("c.s.{name}"),
        primary_keys: vec!["id".into()],
        timestamp_key: None,
        columns: vec![
            column("id", "bigint"),
            column("spend", "double"),
            column("visits", "bigint"),
        ],
        comment: None,
    };
    h.services
        .ai
        .create_feature_table(&int("admin"), req)
        .await
        .unwrap();
    set_snapshot(h, name, 9);
}

/// SQL function c.s.<name>(a DOUBLE, b BIGINT) = a / b.
async fn ratio(h: &Harness, name: &str) {
    let req = NewObject {
        catalog_name: Some("c".into()),
        schema_name: Some("s".into()),
        name: name.into(),
        comment: None,
        spec: SpecRequest::Function {
            input_params: vec![
                FunctionParam {
                    name: "a".into(),
                    type_text: "DOUBLE".into(),
                },
                FunctionParam {
                    name: "b".into(),
                    type_text: "BIGINT".into(),
                },
            ],
            data_type: "DOUBLE".into(),
            routine_body: Some("SQL".into()),
            routine_definition: "a / b".into(),
        },
    };
    h.services.objects.create(&int("admin"), req).await.unwrap();
}

fn online_req(table: &str) -> CreateOnlineTable {
    CreateOnlineTable {
        feature_table: format!("c.s.{table}"),
        instance: "db1".into(),
        ..Default::default()
    }
}

fn spec_req(name: &str, table: &str, function: &str) -> CreateFeatureSpec {
    CreateFeatureSpec {
        full_name: format!("c.s.{name}"),
        lookups: vec![LookupRequest {
            table: format!("c.s.{table}"),
            lookup_key: vec!["customer_id".into()],
            features: vec!["spend".into(), "visits".into()],
            rename: BTreeMap::from([("spend".to_string(), "spend_30d".to_string())]),
        }],
        functions: vec![FunctionRequest {
            function: format!("c.s.{function}"),
            bindings: BTreeMap::from([
                ("a".to_string(), "spend_30d".to_string()),
                ("b".to_string(), "visits".to_string()),
            ]),
            output_name: "spend_per_visit".into(),
        }],
        comment: Some("churn features".into()),
    }
}

/// Pretend the online table's copy of `table` landed.
fn land_copy(h: &Harness, table: &str) {
    let mut mem = h.mem.lock().unwrap();
    let t = mem
        .synced
        .iter_mut()
        .find(|t| t.source_table == format!("c.s.{table}"))
        .unwrap();
    t.synced_snapshot_id = Some(t.snapshot_id);
    t.synced_at = Some(Utc::now());
}

/// Feature tables fs_cust (online) and fs_cust2, function fs_ratio and spec
/// fs_spec, once; the recording driver's objects.
async fn seed_features(h: &Harness) {
    let seeded = h
        .mem
        .lock()
        .unwrap()
        .tables
        .iter()
        .any(|t| t.name == "fs_cust");
    if seeded {
        return;
    }
    feature_table(h, "fs_cust").await;
    feature_table(h, "fs_cust2").await;
    ratio(h, "fs_ratio").await;
    let (admin, oltp, ai) = (int("admin"), &h.services.oltp, &h.services.ai);
    oltp.create_online_table(&admin, online_req("fs_cust"))
        .await
        .unwrap();
    ai.create_feature_spec(&admin, spec_req("fs_spec", "fs_cust", "fs_ratio"))
        .await
        .unwrap();
}

/// The phase 17 (P17c) operations `drive_feature_serving` drives.
pub const OPERATIONS: [&str; 5] = [
    "listOnlineTables",
    "createOnlineTable",
    "listFeatureSpecs",
    "createFeatureSpec",
    "getFeatureSpec",
];

/// Drivers of the phase 17 (P17c) operations, seeding what they read first
/// (seeding's checks are dropped).
pub async fn drive_feature_serving(h: &Harness, op: &str, p: &Principal) -> Outcome {
    if !OPERATIONS.contains(&op) {
        return None;
    }
    seed_features(h).await;
    h.authz.take();
    let (oltp, ai) = (&h.services.oltp, &h.services.ai);
    Some(match op {
        "listOnlineTables" => oltp.list_online_tables(p).await.map(drop),
        "createOnlineTable" => oltp
            .create_online_table(p, online_req("fs_cust2"))
            .await
            .map(drop),
        "listFeatureSpecs" => ai.list_feature_specs(p).await.map(drop),
        "createFeatureSpec" => ai
            .create_feature_spec(p, spec_req("fs_spec9", "fs_cust", "fs_ratio"))
            .await
            .map(drop),
        _ => ai.get_feature_spec(p, "c.s.fs_spec").await.map(drop),
    })
}

async fn features_seeded() -> Harness {
    let h = seeded().await;
    seed_features(&h).await;
    h
}

// covers("AC-AI17-41")
#[tokio::test]
async fn publishing_online_queues_one_synced_copy_per_feature_table() {
    let h = features_seeded().await;
    let (admin, oltp) = (int("admin"), &h.services.oltp);
    let listed = oltp.list_online_tables(&admin).await.unwrap();
    assert_eq!(listed.len(), 1);
    let t = &listed[0];
    assert_eq!(t.feature_table, "c.s.fs_cust");
    assert_eq!(t.primary_keys, vec!["id".to_string()]);
    assert_eq!(t.instance, "db1");
    assert_eq!(t.synced.target_table, "online.s__fs_cust");
    assert_eq!(t.state.as_str(), "PROVISIONING");
    assert!(t.behind);
    let job = t.synced.last_job_id;
    assert!(h.mem.lock().unwrap().jobs.iter().any(|j| j.id == job));

    let again = oltp
        .create_online_table(&admin, online_req("fs_cust"))
        .await;
    assert!(
        matches!(again, Err(AppError::AlreadyExists(_))),
        "{again:?}"
    );
    let plain = oltp.create_online_table(&admin, online_req("t3")).await;
    assert!(
        matches!(plain, Err(AppError::InvalidParameter(m)) if m.contains("not a feature table"))
    );

    land_copy(&h, "fs_cust");
    let t = oltp.list_online_tables(&admin).await.unwrap().remove(0);
    assert_eq!((t.state.as_str(), t.behind), ("ONLINE", false));
    set_snapshot(&h, "fs_cust", 10);
    let synced_id = t.synced.id.to_string();
    oltp.refresh_synced(&admin, &synced_id).await.unwrap();
    let t = oltp.list_online_tables(&admin).await.unwrap().remove(0);
    assert_eq!((t.state.as_str(), t.behind), ("SYNCING", true));

    deny(&h, "can_select");
    assert!(
        oltp.list_online_tables(&ext("eve"))
            .await
            .unwrap()
            .is_empty()
    );
    h.authz.denied.lock().unwrap().clear();
    deny(&h, "can_manage");
    let err = oltp
        .create_online_table(&ext("eve"), online_req("fs_cust2"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
    // Deleting the synced table removes the online table with it.
    h.authz.denied.lock().unwrap().clear();
    oltp.delete_synced(&admin, &synced_id).await.unwrap();
    assert!(oltp.list_online_tables(&admin).await.unwrap().is_empty());
}

// covers("AC-AI17-42")
#[tokio::test]
async fn feature_specs_are_checked_function_securables() {
    let h = features_seeded().await;
    let (admin, ai) = (int("admin"), &h.services.ai);
    let spec = ai.get_feature_spec(&admin, "c.s.fs_spec").await.unwrap();
    assert_eq!(
        spec.outputs(),
        vec!["spend_30d", "visits", "spend_per_visit"]
    );
    assert_eq!(spec.object.audit.owner, "admin");
    assert_eq!(spec.lookups[0].table, "c.s.fs_cust");
    let listed = ai.list_feature_specs(&admin).await.unwrap();
    assert_eq!(listed.len(), 1);
    // It is one of the schema's functions, and a plain function is no spec.
    let o = h
        .services
        .objects
        .get(&admin, SecurableKind::Function, "c.s.fs_spec")
        .await
        .unwrap();
    assert!(matches!(o.spec, ObjectSpec::FeatureSpec { .. }));
    assert!(ai.get_feature_spec(&admin, "c.s.fs_ratio").await.is_err());
}

// covers("AC-AI17-42")
#[tokio::test]
async fn feature_spec_shapes_and_privileges_are_checked() {
    let h = features_seeded().await;
    let (admin, ai) = (int("admin"), &h.services.ai);
    let bad = |patch: &dyn Fn(&mut CreateFeatureSpec)| {
        let mut req = spec_req("fs_bad", "fs_cust", "fs_ratio");
        patch(&mut req);
        req
    };
    let cases: Vec<(CreateFeatureSpec, &str)> = vec![
        (
            bad(&|r| r.lookups[0].table = "c.s.t3".into()),
            "not a feature table",
        ),
        (
            bad(&|r| r.lookups[0].lookup_key.push("x".into())),
            "lookup keys",
        ),
        (
            bad(&|r| r.lookups[0].features.push("nope".into())),
            "no column nope",
        ),
        (
            bad(&|r| {
                r.functions[0].bindings.remove("b");
            }),
            "not bound",
        ),
        (
            bad(&|r| r.functions[0].output_name = "visits".into()),
            "twice",
        ),
    ];
    for (req, why) in cases {
        let err = ai.create_feature_spec(&admin, req).await.unwrap_err();
        assert!(
            matches!(&err, AppError::InvalidParameter(m) if m.contains(why)),
            "{why}: {err:?}"
        );
    }
    deny(&h, "can_execute");
    let err = ai
        .create_feature_spec(&ext("eve"), spec_req("fs_x", "fs_cust", "fs_ratio"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
}

fn feature_endpoint() -> crate::domain::ai::ServingConfig {
    let mut c = external("openai", Task::Chat);
    let e = &mut c.served_entities[0];
    e.name = "features".into();
    e.entity_name = Some("c.s.fs_spec".into());
    e.external_model = None;
    e.entity_type = Some(EntityType::FeatureSpec);
    c
}

// covers("AC-AI17-43")
#[tokio::test]
async fn feature_sessions_run_with_the_creators_rights() {
    let h = features_seeded().await;
    let s = &h.services.ai;
    deny(&h, "can_execute");
    let err = s
        .create_endpoint(&ext("eve"), "fs-ep", feature_endpoint())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::PermissionDenied(m) if m.contains("feature spec")),
        "{err:?}"
    );
    h.authz.denied.lock().unwrap().clear();
    let ep = s
        .create_endpoint(&int("admin"), "fs-ep", feature_endpoint())
        .await
        .unwrap();
    assert_eq!(ep.endpoint.state.as_str(), "READY");

    record_principal(&h, "carol");
    let err = s
        .feature_session(caller("carol"), "fs-ep", "features")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::FailedPrecondition(m) if m.contains("no copy yet")),
        "{err:?}"
    );
    land_copy(&h, "fs_cust");
    let session = s
        .feature_session(caller("carol"), "fs-ep", "features")
        .await
        .unwrap();
    assert_eq!(session.principal, "carol");
    let l = &session.lookups[0];
    assert!(l.database.starts_with("db_"));
    assert_eq!(l.pg_table, "online.s__fs_cust");
    assert_eq!(l.primary_keys, vec!["id".to_string()]);
    assert_eq!(l.lookup_key, vec!["customer_id".to_string()]);
    let f = &session.functions[0];
    assert_eq!(
        (f.definition.as_str(), f.data_type.as_str()),
        ("a / b", "DOUBLE")
    );
    assert_eq!(f.params.len(), 2);
    let wire = serde_json::to_string(&session).unwrap();
    assert!(
        !wire.contains("token"),
        "no secret in a feature session: {wire}"
    );
}

// covers("AC-AI17-43")
#[tokio::test]
async fn feature_sessions_are_refused_without_query_or_the_creators_select() {
    let h = features_seeded().await;
    let s = &h.services.ai;
    s.create_endpoint(&int("admin"), "fs-ep", feature_endpoint())
        .await
        .unwrap();
    land_copy(&h, "fs_cust");
    record_principal(&h, "carol");
    let err = s
        .feature_session(caller("carol"), "fs-ep", "nope")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::FailedPrecondition(_)), "{err:?}");
    deny(&h, "can_select");
    let err = s
        .feature_session(caller("carol"), "fs-ep", "features")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::PermissionDenied(m) if m.contains("SELECT") && m.contains("admin")),
        "{err:?}"
    );
    h.authz.denied.lock().unwrap().clear();
    deny(&h, "can_query");
    let err = s
        .feature_session(caller("carol"), "fs-ep", "features")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::PermissionDenied(m) if m.contains("CAN_QUERY")),
        "{err:?}"
    );
}

#[tokio::test]
async fn a_dropped_function_or_table_is_a_failed_precondition() {
    let h = features_seeded().await;
    let s = &h.services.ai;
    s.create_endpoint(&int("admin"), "fs-ep", feature_endpoint())
        .await
        .unwrap();
    land_copy(&h, "fs_cust");
    record_principal(&h, "carol");
    {
        let mut mem = h.mem.lock().unwrap();
        mem.phase9
            .objects
            .retain(|o| !(o.name == "fs_ratio" && matches!(o.spec, ObjectSpec::Function { .. })));
    }
    ratio(&h, "fs_ratio").await;
    let err = s
        .feature_session(caller("carol"), "fs-ep", "features")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::FailedPrecondition(m) if m.contains("replaced")),
        "{err:?}"
    );
}

/// The recording guard (P-AUTHZ-02) for this phase's operations alone, so
/// it holds while other phases' drivers are being written.
#[tokio::test]
async fn feature_serving_operations_make_exactly_their_declared_checks() {
    let h = seeded().await;
    let p = ext("eve");
    let mut driven = 0;
    for (op, declared) in all_operations().filter(|(op, _)| OPERATIONS.contains(op)) {
        h.authz.take();
        let outcome = drive_feature_serving(&h, op, &p).await.expect("a driver");
        outcome.unwrap_or_else(|e| panic!("{op}: {e:?}"));
        let calls = without_gate(op, h.authz.take());
        assert_declared(op, declared, &calls);
        driven += 1;
    }
    assert_eq!(driven, OPERATIONS.len());
}
