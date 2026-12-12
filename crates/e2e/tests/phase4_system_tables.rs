//! Phase-4 exit criteria for the system tables in saas (contracts/
//! architecture.yaml#rollout.phase_4, business-spec system_catalog): audit
//! events and finished jobs reach system.access.audit and
//! system.lakeflow.job_runs through system_export jobs an agent runs; the
//! system catalog refuses every change, also from admins, and is read with
//! an ordinary SELECT grant; the name system is reserved.
//!
//! This binary's metastore exports every few seconds (use_system_export);
//! phase4_system_hybrid.rs runs the export scenario in hybrid.

use anyhow::{Result, ensure};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::audit::{Tagged, now_ms};
use lake_e2e::harness::metastore::use_system_export;
use lake_e2e::harness::system::{self, AUDIT, CATALOG, JOB_RUNS};
use lake_e2e::harness::{AgentProcess, Stack, exclusive, unique};
use serde_json::{Value, json};

const CATALOGS: &str = "/2.1/unity-catalog/catalogs";
const ICEBERG: &str = "/2.1/unity-catalog/iceberg/v1/catalogs/system";
/// Grantee of the refused grants (they must not land, so any name will do).
const GRANTEE: &str = "e2e_sys_grantee";

fn system_stack() -> Result<Stack> {
    use_system_export()?;
    Stack::up()
}

/// Names of the business-spec system_catalog columns, in order.
const AUDIT_COLUMNS: &[&str] = &[
    "event_id",
    "event_time",
    "account_id",
    "workspace_id",
    "principal",
    "internal",
    "job_id",
    "source_address",
    "user_agent",
    "service",
    "action",
    "method",
    "path",
    "status_code",
    "error_code",
    "request_params",
];
const JOB_RUN_COLUMNS: &[&str] = &[
    "job_id",
    "account_id",
    "workspace_id",
    "kind",
    "status",
    "owner",
    "run_as",
    "attempt",
    "max_attempts",
    "error",
    "created_at",
    "finished_at",
    "updated_at",
    "workflow_id",
    "workflow_run_id",
];

// covers("AC-SYS-01")
#[tokio::test]
async fn events_and_finished_jobs_reach_the_system_tables_and_a_replay_changes_nothing() {
    let _serial = exclusive().await;
    let stack = system_stack().unwrap();
    system::export_round_trip(&stack).await.unwrap();
}

fn check_table(tables: &Value, table: &str, key: &str, columns: &[&str]) -> Result<()> {
    let t = system::table_state(tables, table);
    let t = t.ok_or_else(|| anyhow::anyhow!("no {table} in {tables}"))?;
    ensure!(t["key_columns"] == json!([key]), "{t}");
    let names: Vec<&str> = t["columns"]
        .as_array()
        .map(|c| c.iter().filter_map(|c| c["name"].as_str()).collect())
        .unwrap_or_default();
    ensure!(names == columns, "{table} columns {names:?}");
    let types = ["string", "long", "int", "boolean", "timestamp"];
    let all_typed = t["columns"].as_array().is_some_and(|c| {
        c.iter()
            .all(|c| types.iter().any(|ty| c["type"] == json!(ty)))
    });
    ensure!(all_typed, "{t}");
    ensure!(t["pending_rows"].is_u64(), "{t}");
    Ok(())
}

#[tokio::test]
async fn list_system_tables_describes_both_tables_to_account_admins_only() {
    let stack = system_stack().unwrap();
    let tables = stack.account_admin().system_tables().await.unwrap();
    assert_eq!(tables["catalog"], json!(CATALOG), "{tables}");
    check_table(&tables, AUDIT, "event_id", AUDIT_COLUMNS).unwrap();
    check_table(&tables, JOB_RUNS, "job_id", JOB_RUN_COLUMNS).unwrap();
    let outsider = stack.user(&unique("e2e_sys_outsider"));
    let (s, v) = outsider
        .call("GET", "/1.0/lake/system-tables", None, &[])
        .await
        .unwrap();
    assert_eq!(s, 403, "{v}");
}

/// The admins the contract names: metastore admin and account admin.
fn admins(stack: &Stack) -> Vec<String> {
    let mut names = vec![stack.admin_name(), stack.account_admin_name()];
    names.dedup();
    names
}

/// One attempted change: who, how, and whether only 403 will do (else 400 or 403).
struct Attempt {
    what: &'static str,
    internal: bool,
    method: &'static str,
    path: String,
    body: Option<Value>,
    forbidden_only: bool,
}

fn attempt(
    what: &'static str,
    internal: bool,
    method: &'static str,
    path: String,
    body: Option<Value>,
) -> Attempt {
    Attempt {
        what,
        internal,
        method,
        path,
        body,
        forbidden_only: true,
    }
}

/// A grant of a privilege outside system_catalog.grantable.
fn bad_grant(what: &'static str, securable: &str, name: &str, privilege: &str) -> Attempt {
    let path = format!("/2.1/unity-catalog/permissions/{securable}/{name}");
    let body = json!({ "changes": [{ "principal": GRANTEE, "add": [privilege] }] });
    Attempt {
        forbidden_only: false,
        ..attempt(what, false, "PATCH", path, Some(body))
    }
}

/// Every create, write and drop in the system catalog.
fn writes() -> Vec<Attempt> {
    let schema = json!({ "type": "struct", "schema-id": 0, "fields": [
        { "id": 1, "name": "x", "type": "string", "required": false }
    ]});
    vec![
        attempt(
            "createSchema",
            false,
            "POST",
            "/2.1/unity-catalog/schemas".into(),
            Some(json!({ "name": unique("s"), "catalog_name": CATALOG })),
        ),
        attempt(
            "icebergCreateNamespace",
            true,
            "POST",
            format!("{ICEBERG}/namespaces"),
            Some(json!({ "namespace": [unique("s")] })),
        ),
        attempt(
            "icebergCreateTable",
            true,
            "POST",
            format!("{ICEBERG}/namespaces/access/tables"),
            Some(json!({ "name": unique("t"), "schema": schema })),
        ),
        attempt(
            "icebergCommitTable",
            true,
            "POST",
            format!("{ICEBERG}/namespaces/access/tables/audit"),
            Some(json!({ "requirements": [], "updates": [] })),
        ),
        attempt(
            "icebergDropTable",
            true,
            "DELETE",
            format!("{ICEBERG}/namespaces/access/tables/audit"),
            None,
        ),
    ]
}

/// Every create, write, drop, policy, ownership transfer and non-grantable
/// grant on the system catalog that `admin` attempts.
fn attempts(admin: &str) -> Vec<Attempt> {
    let table = format!("{CATALOG}.{AUDIT}");
    let mut all = writes();
    all.extend([
        attempt(
            "setRowFilter",
            false,
            "PUT",
            format!("/1.0/lake/tables/{table}/row-filter"),
            Some(json!({ "expression": "true" })),
        ),
        attempt(
            "setColumnMask",
            false,
            "PUT",
            format!("/1.0/lake/tables/{table}/column-masks/principal"),
            Some(json!({ "expression": "'x'" })),
        ),
        attempt(
            "updateCatalog owner",
            false,
            "PATCH",
            format!("{CATALOGS}/{CATALOG}"),
            Some(json!({ "owner": admin })),
        ),
        bad_grant("MODIFY on the catalog", "catalog", CATALOG, "MODIFY"),
        bad_grant("MODIFY on a table", "table", &table, "MODIFY"),
        bad_grant(
            "CREATE SCHEMA on the catalog",
            "catalog",
            CATALOG,
            "CREATE SCHEMA",
        ),
    ]);
    all
}

/// `admin` is refused every change; the metastore admin hears the
/// read-only copy (an account admin may be refused earlier by its checks).
async fn refuse_changes(stack: &Stack, admin: &str) -> Result<()> {
    let read_only_copy = admin == stack.admin_name();
    for a in attempts(admin) {
        let api: Api = if a.internal {
            stack.job(admin)
        } else {
            stack.user(admin)
        };
        let (status, body) = api.call(a.method, &a.path, a.body.clone(), &[]).await?;
        let what = format!("{} as {admin}: HTTP {status} {body}", a.what);
        if a.forbidden_only {
            ensure!(status == 403, "{what}");
            ensure!(
                !read_only_copy || body.to_string().contains("read-only"),
                "{what}"
            );
        } else {
            ensure!(status == 400 || status == 403, "{what}");
        }
    }
    Ok(())
}

async fn check_catalog_types(stack: &Stack) -> Result<()> {
    let (s, system) = stack.admin().get_catalog(CATALOG).await?;
    ensure!(s == 200, "{system}");
    ensure!(
        system["catalog_type"] == json!("SYSTEM_CATALOG"),
        "{system}"
    );
    ensure!(system["owner"] == json!("system"), "{system}");
    let sb = stack.sandbox(&unique("e2e_sys_owner"), &[]).await?;
    let (s, managed) = stack.admin().get_catalog(&sb.catalog).await?;
    ensure!(
        s == 200 && managed["catalog_type"] == json!("MANAGED_CATALOG"),
        "{managed}"
    );
    Ok(())
}

// covers("AC-SYS-02")
#[tokio::test]
async fn the_system_catalog_refuses_every_change_even_from_admins() {
    let _serial = exclusive().await;
    let stack = system_stack().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    system::wait_exported_after(&stack, &[AUDIT], 0)
        .await
        .unwrap();
    check_catalog_types(&stack).await.unwrap();
    for admin in admins(&stack) {
        refuse_changes(&stack, &admin).await.unwrap();
    }
    // Nothing changed: still owned by system, still the system catalog.
    check_catalog_types(&stack).await.unwrap();
    let tables = stack.account_admin().system_tables().await.unwrap();
    assert!(system::table_state(&tables, AUDIT).is_some(), "{tables}");
}

/// The metastore admin's grant on the audit table is itself an event.
async fn check_grant_audited(stack: &Stack, since: i64, reader: &str) -> Result<()> {
    let filters = [
        ("principal", stack.admin_name()),
        ("action", "updatePermissions".to_string()),
        ("start_time", since.to_string()),
    ];
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let events = stack
        .account_admin()
        .all_audit_events(lake_e2e::clients::audit::ACCOUNT_EVENTS, &filters)
        .await?;
    let path = format!("/permissions/table/{CATALOG}.{AUDIT}");
    let grant = events.iter().find(|e| {
        e["path"].as_str().is_some_and(|p| p.ends_with(&path))
            && e["request_params"]["changes"][0]["principal"] == json!(reader)
    });
    ensure!(
        grant.is_some_and(|g| g["status_code"] == json!(200)),
        "{events:#?}"
    );
    Ok(())
}

// covers("AC-SYS-02")
#[tokio::test]
async fn select_granted_on_a_system_table_lets_the_grantee_read_it_with_duckdb() {
    let _serial = exclusive().await;
    let stack = system_stack().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    system::wait_exported_after(&stack, &[AUDIT], 0)
        .await
        .unwrap();
    let since = now_ms() - 1_000;
    let reader = unique("e2e_sys_grantee");
    let audit = format!("SELECT event_id FROM lake.{AUDIT} LIMIT 1");
    let jobs = format!("SELECT job_id FROM lake.{JOB_RUNS} LIMIT 1");
    assert!(
        system::row_count(&stack, &reader, &audit).await.is_err(),
        "readable by default"
    );
    let admin = stack.admin();
    admin
        .grant("catalog", CATALOG, &reader, &["USE CATALOG"])
        .await
        .unwrap();
    admin
        .grant("schema", "system.access", &reader, &["USE SCHEMA"])
        .await
        .unwrap();
    let table = format!("{CATALOG}.{AUDIT}");
    admin
        .grant("table", &table, &reader, &["SELECT"])
        .await
        .unwrap();
    system::expect_rows(&stack, &reader, &audit, 1)
        .await
        .unwrap();
    assert!(
        system::row_count(&stack, &reader, &jobs).await.is_err(),
        "SELECT on access.audit reached lakeflow.job_runs"
    );
    check_grant_audited(&stack, since, &reader).await.unwrap();
}

// covers("AC-SYS-03")
#[tokio::test]
async fn the_name_system_is_reserved_for_the_catalog_and_the_principal() {
    let stack = system_stack().unwrap();
    let t = Tagged::new();
    let body = json!({ "name": CATALOG });
    let (s, v) = t
        .call(&stack.admin(), "POST", CATALOGS, Some(body))
        .await
        .unwrap();
    assert!(
        matches!(s, 400 | 403 | 409),
        "createCatalog system: {s} {v}"
    );
    for token in ["dev:system", "devjob:system"] {
        let api = Api::new(&stack.base, token);
        let (s, v) = t.call(&api, "GET", CATALOGS, None).await.unwrap();
        assert_eq!(s, 401, "{token}: {v}");
        assert_eq!(v["error_code"], json!("UNAUTHENTICATED"), "{token}: {v}");
    }
    let (s, system) = stack.admin().get_catalog(CATALOG).await.unwrap();
    assert_eq!(s, 200, "{system}");
    assert_eq!(system["owner"], json!("system"), "{system}");
    assert_eq!(system["catalog_type"], json!("SYSTEM_CATALOG"), "{system}");
    let events = t.settled(&stack).await.unwrap();
    assert_eq!(events.len(), 3, "{events:#?}");
    let refused: Vec<&Value> = events
        .iter()
        .filter(|e| e["status_code"] == json!(401))
        .collect();
    assert_eq!(refused.len(), 2, "{events:#?}");
    for e in refused {
        assert!(e["principal"].is_null(), "a token named system: {e}");
    }
}
