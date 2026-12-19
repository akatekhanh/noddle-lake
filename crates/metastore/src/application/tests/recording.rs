//! Every operation makes exactly its declared checks (P-AUTHZ-02), after
//! exactly one workspace gate (AC-WS-01).

use std::collections::HashSet;

use serde_json::json;

use super::super::authz::{all_operations, is_platform_operation, relation_of};
use super::super::jobs::SubmitJob;
use super::super::serving::CreateMart;
use super::fakes::{Call, Harness, harness};
use super::{Seeded, change, create_table, ext, ns, path, seed};
use crate::domain::GroupChange;
use lake_catalog::application::bindings::{UpdateBindings, UpdateCatalog};
use lake_catalog::application::catalogs::{CreateCatalog, CreateSchema};
use lake_catalog::application::credentials::TableOperation;
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_kernel::application::AppError;
use lake_kernel::application::PageRequest;
use lake_kernel::application::authz::{CheckSpec, Mode, WORKSPACE_GATE};
use lake_kernel::domain::principal::principal_id;
use lake_kernel::domain::{Principal, Tenant};

type Outcome = Option<Result<(), AppError>>;

fn grant(principal: &str, privilege: &str) -> Vec<RawChange> {
    vec![RawChange {
        principal: principal.into(),
        add: vec![privilege.into()],
        remove: vec![],
    }]
}

fn table_id(h: &Harness) -> String {
    let mem = h.mem.lock().unwrap();
    mem.tables
        .iter()
        .find(|t| t.name == "t")
        .unwrap()
        .id
        .to_string()
}

fn table_ref(full_name: &str) -> SecurableRef<'_> {
    SecurableRef {
        securable_type: "table",
        full_name,
    }
}

async fn drive_uc(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services;
    let pg = PageRequest::default;
    Some(match op {
        "getMetastoreSummary" => s.catalogs.metastore_summary(p).await.map(drop),
        "listCatalogs" => s.catalogs.list_catalogs(p, pg()).await.map(drop),
        "createCatalog" => {
            // The foreign form (ADR-032) makes both declared checks: CREATE
            // CATALOG on the metastore and CREATE FOREIGN CATALOG on the
            // connection.
            let req = CreateCatalog {
                name: "c9".into(),
                connection_name: Some("conn1".into()),
                options: [("database".to_string(), "app".to_string())].into(),
                ..Default::default()
            };
            s.catalogs.create_catalog(p, req).await.map(drop)
        }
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
        "getPermissions" => s
            .permissions
            .get(p, table_ref("c.s.t"), None)
            .await
            .map(drop),
        "updatePermissions" => {
            let r = s
                .permissions
                .update(p, table_ref("c.s.t"), grant("bob", "SELECT"));
            r.await.map(drop)
        }
        "getSchema" => s.catalogs.get_schema(p, "c.s").await.map(drop),
        "getEffectivePermissions" => s
            .permissions
            .effective(p, table_ref("c.s.t"), Some("bob"))
            .await
            .map(drop),
        "generateTemporaryTableCredentials" => s
            .credentials
            .temporary_table_credentials(p, &table_id(h), TableOperation::ReadWrite)
            .await
            .map(drop),
        _ => return None,
    })
}

async fn drive_iceberg(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.iceberg;
    let pg = PageRequest::default;
    Some(match op {
        "icebergGetConfig" => s.config(p, Some("c")).await.map(drop),
        "icebergListNamespaces" => s.list_namespaces(p, "c", None, pg()).await.map(drop),
        "icebergCreateNamespace" => s
            .create_namespace(p, "c", &["n9".into()], Default::default())
            .await
            .map(drop),
        "icebergLoadNamespace" => s.load_namespace(p, "c", "s").await.map(drop),
        "icebergNamespaceExists" => s.namespace_exists(p, "c", "s").await,
        "icebergListTables" => s.list_tables(p, "c", "s", pg()).await.map(drop),
        "icebergCreateTable" => s
            .create_table(p, &ns(), create_table("t9"), true)
            .await
            .map(drop),
        "icebergLoadTable" => s.load_table(p, &path("t"), true).await.map(drop),
        "icebergTableExists" => s.table_exists(p, &path("t")).await,
        "icebergCommitTable" => s.commit_table(p, "c", change("t")).await.map(drop),
        "icebergDropTable" => s.drop_table(p, &path("t2")).await,
        "icebergCommitTransaction" => s.commit_transaction(p, "c", vec![change("t")]).await,
        _ => return None,
    })
}

async fn drive_jobs(h: &Harness, op: &str, p: &Principal, job: &str) -> Outcome {
    let s = &h.services.jobs;
    Some(match op {
        "submitJob" => {
            let req = SubmitJob {
                kind: "ingest".into(),
                max_attempts: Some(1),
                payload: json!(null),
            };
            s.submit(p, req).await.map(drop)
        }
        "listJobs" => s.list(p, Default::default()).await.map(drop),
        "getJob" => s.get(p, job).await.map(drop),
        "cancelJob" => s.cancel(p, job).await.map(drop),
        "getJobPermissions" => s.get_permissions(p, job).await.map(drop),
        "updateJobPermissions" => s
            .update_permissions(p, job, grant("bob", "CAN_VIEW"))
            .await
            .map(drop),
        _ => return None,
    })
}

async fn drive_governance(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    let s = &h.services;
    let pg = PageRequest::default;
    let ws = ids.workspace.as_str();
    Some(match op {
        "updateCatalog" => {
            let req = UpdateCatalog {
                comment: Some("hello".into()),
                ..Default::default()
            };
            s.bindings.update_catalog(p, "c", req).await.map(drop)
        }
        "getBindings" => s.bindings.get(p, "catalog", "c").await.map(drop),
        "updateBindings" => {
            let req = UpdateBindings {
                add: vec![(ws.to_string(), "BINDING_TYPE_READ_ONLY".into())],
                remove: vec![],
            };
            s.bindings.update(p, "catalog", "c", req).await.map(drop)
        }
        "listWorkspaces" => s.workspaces.list(p, pg()).await.map(drop),
        "getCurrentPrincipal" => s.account.me(p).await.map(drop),
        "listAccountWorkspaces" => s.account.workspaces(p).await.map(drop),
        "listAccountWorkspaceMembers" => s.account.members(p, ws).await.map(drop),
        "getDataPlanes" => s.account.data_planes(p).await.map(drop),
        "createWorkspace" => s.workspaces.create(p, "w9", None).await.map(drop),
        "getWorkspace" => s.workspaces.get(p, ws).await.map(drop),
        "listWorkspaceMembers" => s.workspaces.members(p, ws).await.map(drop),
        "updateWorkspaceMembers" => s
            .workspaces
            .update_members(p, ws, grant("bob", "MEMBER"))
            .await
            .map(drop),
        _ => return None,
    })
}

async fn drive_identity_serving(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    let s = &h.services;
    Some(match op {
        "listGroups" => s.groups.list(p, None).await.map(drop),
        "createGroup" => s.groups.create(p, "g9", vec!["bob".into()]).await.map(drop),
        "getGroup" => s.groups.get(p, &ids.group).await.map(drop),
        "patchGroup" => {
            let changes = vec![GroupChange::AddMembers(vec!["carol".into()])];
            s.groups.patch(p, &ids.group, changes).await.map(drop)
        }
        "deleteGroup" => s.groups.delete(p, &ids.spare_group).await,
        "createDataToken" => s.serving.create_data_token(p, None).await.map(drop),
        "listMarts" => s
            .serving
            .list_marts(p, PageRequest::default())
            .await
            .map(drop),
        "createMart" => {
            let req = CreateMart {
                name: "m9".into(),
                source_table: "c.s.t3".into(),
            };
            s.serving.create_mart(p, req).await.map(drop)
        }
        "refreshMart" => s.serving.refresh_mart(p, &ids.mart).await.map(drop),
        _ => return None,
    })
}

async fn drive_policies(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.policies;
    Some(match op {
        "getTablePolicies" => s.get(p, "c.s.t").await.map(drop),
        "setRowFilter" => s.set_row_filter(p, "c.s.t", "id > 1").await.map(drop),
        "removeRowFilter" => s.remove_row_filter(p, "c.s.t").await.map(drop),
        "setColumnMask" => s
            .set_column_mask(p, "c.s.t", ("id", "id * 0"))
            .await
            .map(drop),
        "removeColumnMask" => s.remove_column_mask(p, "c.s.t", "id").await.map(drop),
        "resolvePolicies" => {
            let id = principal_id("eve");
            h.mem.lock().unwrap().principals.push((id, "eve".into()));
            s.resolve(Tenant::dev(), id, &[table_id(h)]).await.map(drop)
        }
        _ => return None,
    })
}

async fn drive_instances(h: &Harness, op: &str, p: &Principal) -> Outcome {
    use super::super::oltp::CreateInstance;
    let s = &h.services.oltp;
    Some(match op {
        "listDatabaseInstances" => s.list_instances(p, PageRequest::default()).await.map(drop),
        "createDatabaseInstance" => {
            let req = CreateInstance { name: "db9".into() };
            s.create_instance(p, req).await.map(drop)
        }
        "getDatabaseInstance" => s.get_instance(p, "db1").await.map(drop),
        "deleteDatabaseInstance" => s.delete_instance(p, "db2").await,
        "getDatabaseInstancePermissions" => s.get_permissions(p, "db1").await.map(drop),
        "updateDatabaseInstancePermissions" => s
            .update_permissions(p, "db1", grant("bob", "CAN_USE"))
            .await
            .map(drop),
        _ => return None,
    })
}

async fn drive_synced(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    use super::super::oltp::CreateSyncedTable;
    let s = &h.services.oltp;
    let o = &ids.oltp;
    Some(match op {
        "listSyncedTables" => s
            .list_synced(p, "db1", PageRequest::default())
            .await
            .map(drop),
        "createSyncedTable" => {
            let req = CreateSyncedTable {
                instance: "db1".into(),
                source_table: "c.s.t3".into(),
                target_table: "s9".into(),
                mode: None,
            };
            s.create_synced(p, req).await.map(drop)
        }
        "getSyncedTable" => s.get_synced(p, &o.synced).await.map(drop),
        "deleteSyncedTable" => s.delete_synced(p, &o.spare_synced).await.map(drop),
        "refreshSyncedTable" => s.refresh_synced(p, &o.synced).await.map(drop),
        _ => return None,
    })
}

async fn drive_feeds(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    use super::super::oltp::CreateChangeFeed;
    let s = &h.services.oltp;
    let o = &ids.oltp;
    Some(match op {
        "listChangeFeeds" => s
            .list_feeds(p, "db1", PageRequest::default())
            .await
            .map(drop),
        "createChangeFeed" => {
            let req = CreateChangeFeed {
                instance: "db1".into(),
                source_table: "f9".into(),
                target_table: "c.s.t3".into(),
            };
            s.create_feed(p, req).await.map(drop)
        }
        "getChangeFeed" => s.get_feed(p, &o.feed).await.map(drop),
        "deleteChangeFeed" => s.delete_feed(p, &o.spare_feed).await.map(drop),
        "refreshChangeFeed" => s.refresh_feed(p, &o.feed).await.map(drop),
        _ => return None,
    })
}

async fn drive_audit(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    let s = &h.services;
    Some(match op {
        "listAuditEvents" => s.audit.list(p, Default::default()).await.map(drop),
        "listWorkspaceAuditEvents" => s
            .audit
            .list_workspace(p, &ids.workspace, Default::default())
            .await
            .map(drop),
        "listSystemTables" => s.system.list_tables(p).await.map(drop),
        _ => return None,
    })
}

async fn drive_oltp(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    let mut outcome = drive_instances(h, op, p).await;
    if outcome.is_none() {
        outcome = drive_audit(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = drive_synced(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = drive_feeds(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = super::daily::drive_daily(h, op, p).await;
    }
    outcome
}

/// Drivers of the operations of phase 3 and later.
async fn drive_later_phases(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    let mut outcome = drive_policies(h, op, p).await;
    if outcome.is_none() {
        outcome = drive_oltp(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = super::compute::drive_compute(h, op, p, &ids.compute).await;
    }
    if outcome.is_none() {
        outcome = super::tenancy::drive_tenancy(h, op, p).await;
    }
    if outcome.is_none() {
        outcome = super::workflows::drive_workflows(h, op, p, &ids.workflows).await;
    }
    if outcome.is_none() {
        outcome = drive_ai_phases(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = super::catalog_drop::drive_catalog_drop(h, op, p).await;
    }
    outcome
}

/// Drivers of the AI operations: phase 10's, then phase 14's, then the
/// later phases' (dashboards, Q&A spaces, quality monitors).
async fn drive_ai_phases(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    if let Some(outcome) = super::ai::drive_ai(h, op, p).await {
        return Some(outcome);
    }
    let ws = ids.workspace.as_str();
    if let Some(outcome) = super::ai_functions::drive_ai_functions(h, op, p, ws).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::search::drive_search(h, op, p).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::dashboards::drive_dashboards(h, op, p).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::qa_spaces::drive_qa_spaces(h, op, p).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::evaluations::drive_evaluations(h, op, p).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::feature_serving::drive_feature_serving(h, op, p).await {
        return Some(outcome);
    }
    super::quality::drive_quality(h, op, p).await
}

/// Run one operation through its service, in every scenario that exercises a
/// conditional check (external caller, READ_WRITE).
async fn drive(h: &Harness, op: &str, ids: &Seeded) {
    let p = &ext("eve");
    let mut outcome = drive_uc(h, op, p).await;
    if outcome.is_none() {
        outcome = drive_iceberg(h, op, p).await;
    }
    if outcome.is_none() {
        outcome = drive_jobs(h, op, p, &ids.job).await;
    }
    if outcome.is_none() {
        outcome = drive_governance(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = drive_identity_serving(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = drive_later_phases(h, op, p, ids).await;
    }
    if outcome.is_none() {
        outcome = super::metric_views::drive_phase9_and_later(h, op, p, ids).await;
    }
    let Some(r) = outcome else {
        panic!("no driver for {op}: add one when adding an operation");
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

/// Remove the one workspace gate the guard makes; it must come first.
pub(super) fn without_gate(op: &str, mut calls: Vec<Call>) -> HashSet<Call> {
    let gate = format!("workspace:{}", Tenant::dev().workspace_id);
    let first = calls.first().cloned();
    assert!(
        first.is_some_and(|c| !c.filter && c.relation == WORKSPACE_GATE && c.object == gate),
        "{op}: the first check must be the workspace gate, got {calls:?}"
    );
    calls.remove(0);
    calls.into_iter().collect()
}

pub(super) fn assert_declared(op: &str, declared: &[&str], calls: &HashSet<Call>) {
    let raws: Vec<&str> = declared
        .iter()
        .copied()
        .filter(|c| *c != "authenticated")
        .collect();
    let specs: Vec<CheckSpec> = raws
        .iter()
        .filter_map(|c| CheckSpec::parse(c, relation_of))
        .collect();
    assert_eq!(raws.len(), specs.len(), "{op}: unparsable x-authz entry");
    for call in calls {
        assert!(
            specs.iter().any(|s| matches(s, call)),
            "{op}: undeclared check {call:?}"
        );
    }
    for (raw, spec) in raws.iter().zip(&specs) {
        assert!(
            calls.iter().any(|c| matches(spec, c)),
            "{op}: declared {raw:?} but never made"
        );
    }
}

// covers("AC-WS-01")
#[tokio::test]
async fn every_operation_makes_exactly_its_declared_checks() {
    let h = harness();
    let ids = seed(&h).await;
    for (op, declared) in all_operations() {
        // The platform plane's operations have no workspace and no tuple
        // checks (LAKE_PLATFORM_ADMINS; tests/tenancy.rs covers them).
        if is_platform_operation(op) {
            continue;
        }
        // The client-credentials grant has no caller principal (it is how
        // one is obtained), so no guard runs; tests/phase9_ac.rs covers it.
        // Nor do the sign-in operations (ADR-016; lake-auth's tests and
        // tests/sign_in.rs cover them).
        if matches!(
            *op,
            "issueOAuthToken" | "exchangeToken" | "listSignInAccounts"
        ) {
            continue;
        }
        h.authz.take();
        drive(&h, op, &ids).await;
        let calls = without_gate(op, h.authz.take());
        assert_declared(op, declared, &calls);
    }
}
