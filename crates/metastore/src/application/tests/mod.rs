//! Service tests over in-memory fakes. The first test is the handler half of
//! the P-AUTHZ-02 guard: driving every operation through its service with a
//! recording Authorizer must produce exactly the operation's declared checks.

mod fakes;

use std::collections::HashSet;

use chrono::Duration;
use iceberg::spec::{NestedField, PrimitiveType, Schema as IcebergSchema, Type};
use serde_json::json;

use super::authz::{CheckSpec, Mode, OPERATION_CHECKS};
use super::catalogs::{CreateCatalog, CreateSchema, PageRequest};
use super::credentials::TableOperation;
use super::iceberg::{CreateTable, TableChange};
use super::jobs::SubmitJob;
use super::permissions::RawChange;
use super::{AppError, Missing};
use crate::domain::{Principal, RelationTuple, Tenant, TupleOp};
use crate::ports::Consistency;
use fakes::{Call, Harness, harness};

fn ext(name: &str) -> Principal {
    Principal::new(name, Tenant::dev(), true)
}

fn int(name: &str) -> Principal {
    Principal::new(name, Tenant::dev(), false)
}

fn iceberg_schema() -> IcebergSchema {
    IcebergSchema::builder()
        .with_fields(vec![
            NestedField::required(1, "id", Type::Primitive(PrimitiveType::Long)).into(),
        ])
        .build()
        .unwrap()
}

fn create_table(name: &str) -> CreateTable {
    CreateTable {
        name: name.into(),
        location: None,
        schema: iceberg_schema(),
        partition_spec: None,
        write_order: None,
        stage_create: false,
        properties: Default::default(),
    }
}

fn change(table: &str) -> TableChange {
    TableChange {
        namespace: "s".into(),
        table: table.into(),
        requirements: vec![],
        updates: vec![],
    }
}

/// Metastore, catalog c, schema s, tables t and t2, one job.
async fn seed(h: &Harness) -> uuid::Uuid {
    let admin = int("admin");
    h.services
        .bootstrap
        .ensure_metastore(Tenant::dev(), "dev", &["admin".into()])
        .await
        .unwrap();
    let cat = CreateCatalog {
        name: "c".into(),
        ..Default::default()
    };
    h.services
        .catalogs
        .create_catalog(&admin, cat)
        .await
        .unwrap();
    let sch = CreateSchema {
        catalog_name: "c".into(),
        name: "s".into(),
        ..Default::default()
    };
    h.services
        .catalogs
        .create_schema(&admin, sch)
        .await
        .unwrap();
    for t in ["t", "t2"] {
        h.services
            .iceberg
            .create_table(&admin, "c", "s", create_table(t), false)
            .await
            .unwrap();
    }
    let job = SubmitJob {
        kind: "transform".into(),
        max_attempts: None,
        payload: json!({}),
    };
    h.services.jobs.submit(&admin, job).await.unwrap().id
}

/// Run one operation through its service, in every scenario that exercises a
/// conditional check (external caller, READ_WRITE).
async fn drive(h: &Harness, op: &str, job: &str) {
    let (s, p) = (&h.services, &ext("eve"));
    let pg = PageRequest::default;
    let table_id = h
        .mem
        .lock()
        .unwrap()
        .tables
        .iter()
        .find(|t| t.name == "t")
        .unwrap()
        .id
        .to_string();
    let changes = || {
        vec![RawChange {
            principal: "bob".into(),
            add: vec!["SELECT".into()],
            remove: vec![],
        }]
    };
    let job_changes = || {
        vec![RawChange {
            principal: "bob".into(),
            add: vec!["CAN_VIEW".into()],
            remove: vec![],
        }]
    };
    let r: Result<(), AppError> = match op {
        "getMetastoreSummary" => s.catalogs.metastore_summary(p).await.map(drop),
        "listCatalogs" => s.catalogs.list_catalogs(p, pg()).await.map(drop),
        "createCatalog" => s
            .catalogs
            .create_catalog(
                p,
                CreateCatalog {
                    name: "c9".into(),
                    ..Default::default()
                },
            )
            .await
            .map(drop),
        "getCatalog" => s.catalogs.get_catalog(p, "c").await.map(drop),
        "listSchemas" => s.catalogs.list_schemas(p, "c", pg()).await.map(drop),
        "createSchema" => {
            let req = CreateSchema {
                catalog_name: "c".into(),
                name: "s9".into(),
                ..Default::default()
            };
            s.catalogs.create_schema(p, req).await.map(drop)
        }
        "listTables" => s.catalogs.list_tables(p, "c", "s", pg()).await.map(drop),
        "getTable" => s.catalogs.get_table(p, "c.s.t").await.map(drop),
        "getPermissions" => s.permissions.get(p, "table", "c.s.t", None).await.map(drop),
        "updatePermissions" => s
            .permissions
            .update(p, "table", "c.s.t", changes())
            .await
            .map(drop),
        "generateTemporaryTableCredentials" => s
            .credentials
            .temporary_table_credentials(p, &table_id, TableOperation::ReadWrite)
            .await
            .map(drop),
        "icebergGetConfig" => s.iceberg.config(p, Some("c")).await.map(drop),
        "icebergListNamespaces" => s
            .iceberg
            .list_namespaces(p, "c", None, pg())
            .await
            .map(drop),
        "icebergCreateNamespace" => s
            .iceberg
            .create_namespace(p, "c", &["n9".into()], Default::default())
            .await
            .map(drop),
        "icebergLoadNamespace" => s.iceberg.load_namespace(p, "c", "s").await.map(drop),
        "icebergNamespaceExists" => s.iceberg.namespace_exists(p, "c", "s").await,
        "icebergListTables" => s.iceberg.list_tables(p, "c", "s", pg()).await.map(drop),
        "icebergCreateTable" => s
            .iceberg
            .create_table(p, "c", "s", create_table("t9"), true)
            .await
            .map(drop),
        "icebergLoadTable" => s.iceberg.load_table(p, "c", "s", "t", true).await.map(drop),
        "icebergTableExists" => s.iceberg.table_exists(p, "c", "s", "t").await,
        "icebergCommitTable" => s
            .iceberg
            .commit_table(p, "c", "s", "t", change("t"))
            .await
            .map(drop),
        "icebergDropTable" => s.iceberg.drop_table(p, "c", "s", "t2").await,
        "icebergCommitTransaction" => {
            s.iceberg
                .commit_transaction(p, "c", vec![change("t")])
                .await
        }
        "submitJob" => {
            let req = SubmitJob {
                kind: "ingest".into(),
                max_attempts: Some(1),
                payload: json!(null),
            };
            s.jobs.submit(p, req).await.map(drop)
        }
        "getJob" => s.jobs.get(p, job).await.map(drop),
        "cancelJob" => s.jobs.cancel(p, job).await.map(drop),
        "getJobPermissions" => s.jobs.get_permissions(p, job).await.map(drop),
        "updateJobPermissions" => s
            .jobs
            .update_permissions(p, job, job_changes())
            .await
            .map(drop),
        other => panic!("no driver for {other}: add one when adding an operation"),
    };
    r.unwrap_or_else(|e| panic!("{op}: {e:?}"));
}

fn matches(spec: &CheckSpec, call: &Call) -> bool {
    (spec.mode == Mode::Filter) == call.filter
        && spec.relation == call.relation
        && spec
            .object_type
            .is_none_or(|t| t.as_str() == call.object_type)
}

#[tokio::test]
async fn every_operation_makes_exactly_its_declared_checks() {
    let h = harness();
    let job = seed(&h).await.to_string();
    for (op, declared) in OPERATION_CHECKS {
        h.authz.take();
        drive(&h, op, &job).await;
        let calls: HashSet<Call> = h.authz.take().into_iter().collect();
        let specs: Vec<CheckSpec> = declared
            .iter()
            .filter(|c| **c != "authenticated")
            .filter_map(|c| CheckSpec::parse(c))
            .collect();
        for call in &calls {
            assert!(
                specs.iter().any(|s| matches(s, call)),
                "{op}: undeclared check {call:?}"
            );
        }
        for (raw, spec) in declared
            .iter()
            .filter(|c| **c != "authenticated")
            .zip(&specs)
        {
            assert!(
                calls.iter().any(|c| matches(spec, c)),
                "{op}: declared {raw:?} but never made"
            );
        }
    }
}

#[tokio::test]
async fn internal_callers_skip_external_only_checks() {
    let h = harness();
    seed(&h).await;
    h.authz.take();
    h.services
        .iceberg
        .load_table(&int("job"), "c", "s", "t", true)
        .await
        .unwrap();
    assert!(
        h.authz
            .take()
            .iter()
            .all(|c| c.relation != "can_external_use_schema")
    );
}

#[tokio::test]
async fn denied_check_is_permission_denied_with_the_copy_text() {
    let h = harness();
    seed(&h).await;
    h.authz.denied.lock().unwrap().push("can_select".into());
    let err = h
        .services
        .catalogs
        .get_table(&ext("eve"), "c.s.t")
        .await
        .unwrap_err();
    match err {
        AppError::PermissionDenied(m) => assert_eq!(
            m,
            "PERMISSION_DENIED: you do not have SELECT on this table."
        ),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn unbrowsable_catalog_is_not_found() {
    let h = harness();
    seed(&h).await;
    h.authz.denied.lock().unwrap().push("can_browse".into());
    let err = h
        .services
        .catalogs
        .get_catalog(&ext("eve"), "c")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::NotFound(Missing::Catalog, _)));
}

#[tokio::test]
async fn grants_are_validated_and_become_outbox_tuples() {
    let h = harness();
    seed(&h).await;
    let bad = vec![RawChange {
        principal: "bob".into(),
        add: vec!["USE CATALOG".into()],
        remove: vec![],
    }];
    let err = h
        .services
        .permissions
        .update(&int("admin"), "table", "c.s.t", bad)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
    h.mem.lock().unwrap().outbox.clear();
    let ok = vec![RawChange {
        principal: "bob".into(),
        add: vec!["select".into()],
        remove: vec![],
    }];
    let list = h
        .services
        .permissions
        .update(&int("admin"), "table", "c.s.t", ok)
        .await
        .unwrap();
    assert_eq!(list[0].privileges, vec!["SELECT"]);
    let outbox = h.mem.lock().unwrap().outbox.clone();
    assert!(
        matches!(&outbox[..], [TupleOp::Write(RelationTuple { relation, .. })] if relation == "g_select")
    );
}

#[tokio::test]
async fn checks_prefer_fresh_reads_right_after_a_change() {
    let h = harness();
    seed(&h).await;
    h.authz.consistency.lock().unwrap().clear();
    h.services
        .catalogs
        .get_table(&ext("eve"), "c.s.t")
        .await
        .unwrap();
    *h.clock.0.lock().unwrap() += Duration::seconds(11);
    h.services
        .catalogs
        .get_table(&ext("eve"), "c.s.t")
        .await
        .unwrap();
    let seen = h.authz.consistency.lock().unwrap().clone();
    assert_eq!(
        seen,
        vec![Consistency::HigherConsistency, Consistency::MinimizeLatency]
    );
}

#[tokio::test]
async fn a_failed_requirement_is_a_commit_conflict() {
    let h = harness();
    seed(&h).await;
    let mut c = change("t");
    c.requirements = vec![iceberg::TableRequirement::UuidMatch {
        uuid: uuid::Uuid::from_u128(999),
    }];
    let err = h
        .services
        .iceberg
        .commit_table(&int("admin"), "c", "s", "t", c)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::CommitConflict(_)), "{err:?}");
}

#[tokio::test]
async fn staged_create_becomes_visible_on_first_commit() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let mut req = create_table("st");
    req.stage_create = true;
    let staged = h
        .services
        .iceberg
        .create_table(&admin, "c", "s", req, false)
        .await
        .unwrap();
    assert!(staged.metadata_location.is_none());
    assert!(
        h.services
            .catalogs
            .get_table(&admin, "c.s.st")
            .await
            .is_err(),
        "staged tables are invisible"
    );
    let mut c = change("st");
    c.requirements = vec![iceberg::TableRequirement::NotExist];
    let done = h
        .services
        .iceberg
        .commit_table(&admin, "c", "s", "st", c)
        .await
        .unwrap();
    assert!(done.metadata_location.contains("/metadata/00000-"));
    h.services
        .catalogs
        .get_table(&admin, "c.s.st")
        .await
        .unwrap();
}

#[tokio::test]
async fn cancelling_twice_is_rejected_by_the_state_machine() {
    let h = harness();
    let job = seed(&h).await.to_string();
    h.services.jobs.cancel(&int("admin"), &job).await.unwrap();
    let err = h
        .services
        .jobs
        .cancel(&int("admin"), &job)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)));
}
