//! System tables under test (business-spec system_catalog): their export
//! state from listSystemTables, and reads of their rows as a granted
//! principal - a DuckDB worker in saas, a SQL job through an agent in hybrid
//! (where the control plane vends a worker no storage credential).
//!
//! `export_round_trip` is the AC-SYS-01 scenario both deployment modes run.

use super::audit::now_ms;
use super::metastore::{self, Mode};
use super::{AgentProcess, Stack, unique};
use crate::clients::audit::ACCOUNT_EVENTS;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The system catalog (reserved name).
pub const CATALOG: &str = "system";
/// `<schema>.<table>` of the audit log's system table.
pub const AUDIT: &str = "access.audit";
/// `<schema>.<table>` of the job runs' system table.
pub const JOB_RUNS: &str = "lakeflow.job_runs";
/// Upper bound for a row to reach its table: two export intervals after the
/// 30 s export lag, plus a backlog other test binaries left (they run with
/// the export off, and each export takes at most 1,000 rows).
pub const EXPORT_WAIT: Duration = Duration::from_secs(600);
/// How long a SQL job may take.
const JOB_WAIT: Duration = Duration::from_secs(180);
/// How long to watch for a running export before giving up on a replay.
const CATCH_RUNNING: Duration = Duration::from_secs(120);

/// The listSystemTables entry of `table` (`<schema>.<table>`).
pub fn table_state<'a>(tables: &'a Value, table: &str) -> Option<&'a Value> {
    let full_name = json!(format!("{CATALOG}.{table}"));
    tables["tables"]
        .as_array()?
        .iter()
        .find(|t| t["full_name"] == full_name)
}

fn exported_after(tables: &Value, table: &str, after_ms: i64) -> bool {
    table_state(tables, table)
        .and_then(|t| t["last_exported_at"].as_i64())
        .is_some_and(|at| at > after_ms)
}

/// Waits until each of `tables` has an export that committed after
/// `after_ms` (0: any export, i.e. the table exists). Needs an agent.
pub async fn wait_exported_after(stack: &Stack, tables: &[&str], after_ms: i64) -> Result<Value> {
    let admin = stack.account_admin();
    let deadline = Instant::now() + EXPORT_WAIT;
    loop {
        let state = admin.system_tables().await?;
        if tables.iter().all(|t| exported_after(&state, t, after_ms)) {
            return Ok(state);
        }
        if Instant::now() > deadline {
            bail!("no export of {tables:?} after {after_ms} within {EXPORT_WAIT:?}: {state}");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// The metastore admin grants `user` USE CATALOG on the system catalog,
/// USE SCHEMA on access and lakeflow, and SELECT on both tables.
pub async fn grant_read(stack: &Stack, user: &str) -> Result<()> {
    let admin = stack.admin();
    admin
        .grant("catalog", CATALOG, user, &["USE CATALOG"])
        .await?;
    for table in [AUDIT, JOB_RUNS] {
        let (schema, _) = table.split_once('.').context("schema.table")?;
        admin
            .grant(
                "schema",
                &format!("{CATALOG}.{schema}"),
                user,
                &["USE SCHEMA"],
            )
            .await?;
        admin
            .grant("table", &format!("{CATALOG}.{table}"), user, &["SELECT"])
            .await?;
    }
    Ok(())
}

/// The number of rows `sql` (a SELECT over `lake.<schema>.<table>` of the
/// system catalog) returns when `user` runs it.
pub async fn row_count(stack: &Stack, user: &str, sql: &str) -> Result<u64> {
    match metastore::mode() {
        Mode::Saas => {
            let out = stack
                .worker(CATALOG, user)?
                .sql(&format!("SELECT count(*) AS n FROM ({sql}) q"))
                .run()?;
            ensure!(out.ok, "{sql}: {}", out.stderr);
            out.rows(0)
                .first()
                .and_then(|r| r["n"].as_u64())
                .with_context(|| format!("{sql}: no count in {:?}", out.lines))
        }
        Mode::Hybrid => {
            let api = stack.user(user);
            let job = api.submit_sql_job(CATALOG, sql, 1).await?;
            let id = job["id"].as_str().context("job id")?;
            let done = api.wait_job_done(id, JOB_WAIT).await?;
            ensure!(done["status"] == json!("succeeded"), "{sql}: {done}");
            done["result"]["row_counts"][0]
                .as_u64()
                .with_context(|| format!("{sql}: no row count in {done}"))
        }
    }
}

/// `row_count` must be `expected` now.
pub async fn expect_rows(stack: &Stack, user: &str, sql: &str, expected: u64) -> Result<()> {
    let n = row_count(stack, user, sql).await?;
    ensure!(n == expected, "{sql}: {n} rows, expected {expected}");
    Ok(())
}

/// Polls `row_count` until it is `expected` (read errors count as not yet).
pub async fn wait_rows(stack: &Stack, user: &str, sql: &str, expected: u64) -> Result<()> {
    let deadline = Instant::now() + EXPORT_WAIT;
    loop {
        let last = row_count(stack, user, sql).await;
        if matches!(last, Ok(n) if n == expected) {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("{sql}: expected {expected} rows within {EXPORT_WAIT:?}, last {last:?}");
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// One principal's activity before an export: its audit events and a
/// finished SQL job.
pub struct Recorded {
    pub principal: String,
    pub event_ids: Vec<String>,
    pub job_id: String,
    /// Events of the job's own worker (job token: internal, job_id set).
    pub job_events: u64,
}

/// A sandbox, a SQL job run by an agent, and one denied call, all as a new
/// principal; then its live audit events.
pub async fn record_activity(stack: &Stack) -> Result<Recorded> {
    let principal = unique("e2e_sys_actor");
    let sb = stack.sandbox(&principal, &[]).await?;
    let api = stack.user(&principal);
    let table = format!("lake.{}.{}", sb.schema, unique("t"));
    let sql = format!("CREATE TABLE {table} (id INTEGER)");
    let job = api.submit_sql_job(&sb.catalog, &sql, 2).await?;
    let job_id = job["id"].as_str().context("job id")?.to_string();
    let done = api.wait_job_done(&job_id, JOB_WAIT).await?;
    ensure!(done["status"] == json!("succeeded"), "{done}");
    let path = format!("/2.1/unity-catalog/permissions/catalog/{}", sb.catalog);
    let body = json!({ "changes": [{ "principal": principal, "add": ["MANAGE"] }] });
    let (status, denied) = api.call("PATCH", &path, Some(body), &[]).await?;
    ensure!(
        status == 403,
        "a grant without MANAGE: HTTP {status} {denied}"
    );
    let events = settled_events(stack, &principal).await?;
    let job_events = events
        .iter()
        .filter(|e| e["job_id"] == json!(job_id))
        .count();
    ensure!(
        job_events > 0,
        "the job's worker calls left no event: {events:#?}"
    );
    Ok(Recorded {
        event_ids: super::audit::ids(&events),
        principal,
        job_id,
        job_events: u64::try_from(job_events)?,
    })
}

/// The principal's live events once its last call (the denied grant) shows.
async fn settled_events(stack: &Stack, principal: &str) -> Result<Vec<Value>> {
    let admin = stack.account_admin();
    let filters = [("principal", principal.to_string())];
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let events = admin.all_audit_events(ACCOUNT_EVENTS, &filters).await?;
        if events.iter().any(|e| e["status_code"] == json!(403)) {
            tokio::time::sleep(Duration::from_millis(500)).await;
            return admin.all_audit_events(ACCOUNT_EVENTS, &filters).await;
        }
        ensure!(
            Instant::now() < deadline,
            "the denied call left no event: {events:#?}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn audit_rows(filter: &str) -> String {
    format!("SELECT event_id FROM lake.{AUDIT} WHERE {filter}")
}

fn job_rows(filter: &str) -> String {
    format!("SELECT job_id FROM lake.{JOB_RUNS} WHERE {filter}")
}

/// Waits until the recorded events and the job have reached their tables.
pub async fn wait_recorded(stack: &Stack, rec: &Recorded, reader: &str) -> Result<()> {
    let n = u64::try_from(rec.event_ids.len())?;
    let mine = audit_rows(&format!("principal = '{}'", rec.principal));
    wait_rows(stack, reader, &mine, n).await?;
    let job = job_rows(&format!(
        "job_id = '{}' AND status = 'succeeded'",
        rec.job_id
    ));
    wait_rows(stack, reader, &job, 1).await
}

/// Every recorded event is in system.access.audit exactly once with what
/// the live log says, the job is in system.lakeflow.job_runs once, no key
/// is duplicated, and neither the principal system's events nor
/// system_export jobs were exported.
pub async fn check_exported(stack: &Stack, rec: &Recorded, reader: &str) -> Result<()> {
    let p = &rec.principal;
    let n = u64::try_from(rec.event_ids.len())?;
    let listed: Vec<String> = rec.event_ids.iter().map(|id| format!("'{id}'")).collect();
    let checks = [
        (audit_rows(&format!("principal = '{p}'")), n),
        (
            audit_rows(&format!(
                "principal = '{p}' AND event_id IN ({})",
                listed.join(", ")
            )),
            n,
        ),
        (
            audit_rows(&format!(
                "principal = '{p}' AND internal AND job_id = '{}'",
                rec.job_id
            )),
            rec.job_events,
        ),
        (
            audit_rows(&format!(
                "principal = '{p}' AND action = 'updatePermissions' AND service = 'permissions' \
                 AND status_code = 403 AND error_code = 'PERMISSION_DENIED'"
            )),
            1,
        ),
        (
            job_rows(&format!(
                "job_id = '{}' AND kind = 'sql' AND status = 'succeeded' AND run_as = '{p}'",
                rec.job_id
            )),
            1,
        ),
        (audit_rows("principal = 'system'"), 0),
        (job_rows("kind = 'system_export'"), 0),
        (
            format!("SELECT event_id FROM lake.{AUDIT} GROUP BY event_id HAVING count(*) > 1"),
            0,
        ),
        (
            format!("SELECT job_id FROM lake.{JOB_RUNS} GROUP BY job_id HAVING count(*) > 1"),
            0,
        ),
    ];
    for (sql, expected) in checks {
        expect_rows(stack, reader, &sql, expected).await?;
    }
    Ok(())
}

/// The table of a system_export job that is running now, if any.
fn running_export(tables: &Value) -> Option<String> {
    let all = tables["tables"].as_array()?;
    all.iter()
        .find(|t| t["last_job"]["status"] == json!("running"))
        .and_then(|t| t["full_name"].as_str())
        .and_then(|name| name.strip_prefix("system."))
        .map(String::from)
}

/// Kills `agent` while a system_export job runs: the job's lease runs out
/// and agent-2 runs the same cursor range again - a replay when the kill
/// came after the lake commit, a retry when before; both must leave the
/// same table. Returns agent-2 once that table had an export commit after
/// it started (the killed job holds its range until it ends).
pub async fn replay_one_export(stack: &Stack, agent: &mut AgentProcess) -> Result<AgentProcess> {
    let admin = stack.account_admin();
    let deadline = Instant::now() + CATCH_RUNNING;
    let table = loop {
        let tables = admin.system_tables().await?;
        if let Some(table) = running_export(&tables) {
            agent.kill();
            break table;
        }
        ensure!(
            Instant::now() < deadline,
            "no system_export job was seen running within {CATCH_RUNNING:?}: {tables}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let restarted = now_ms();
    let second = AgentProcess::start("agent-2")?;
    wait_exported_after(stack, &[table.as_str()], restarted).await?;
    Ok(second)
}

/// AC-SYS-01: a principal's events and its finished job reach the system
/// tables through system_export jobs run by an agent, readable with a
/// grant and not without; a killed export run again leaves them unchanged.
pub async fn export_round_trip(stack: &Stack) -> Result<()> {
    let mut agent = AgentProcess::start("agent-1")?;
    let rec = record_activity(stack).await?;
    wait_exported_after(stack, &[AUDIT, JOB_RUNS], 0).await?;
    let reader = unique("e2e_sys_reader");
    let any = format!("SELECT event_id FROM lake.{AUDIT} LIMIT 1");
    ensure!(
        row_count(stack, &reader, &any).await.is_err(),
        "a system table was readable without a grant"
    );
    grant_read(stack, &reader).await?;
    wait_recorded(stack, &rec, &reader).await?;
    check_exported(stack, &rec, &reader).await?;
    let _second = replay_one_export(stack, &mut agent).await?;
    check_exported(stack, &rec, &reader).await
}
