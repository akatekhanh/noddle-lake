//! Steps the phase-5 tests share (business-spec tenancy): SQL jobs of an
//! account, data-plane registration and agent state, system-table exports
//! seen from any account, and the short flow the mode matrix runs.

use super::system::{AUDIT, JOB_RUNS, table_state};
use super::tenancy::{Tenant, field_values, workspace_name};
use super::{Sandbox, unique};
use crate::clients::metastore::Api;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long a SQL job may take.
pub const JOB_WAIT: Duration = Duration::from_secs(180);
/// How long an agent may take to connect, or to be seen gone.
pub const AGENT_WAIT: Duration = Duration::from_secs(60);
/// The system-table export lag (business-spec system_catalog), in ms.
pub const EXPORT_LAG_MS: i64 = 30_000;
/// System-table export wait (harness::system::EXPORT_WAIT).
pub const EXPORT_WAIT: Duration = super::system::EXPORT_WAIT;

pub fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("no {key} in {value}"))
}

/// Submits `sql` as `api` in `catalog` and waits for a terminal status.
pub async fn run_sql(api: &Api, catalog: &str, sql: &str) -> Result<Value> {
    let job = api.submit_sql_job(catalog, sql, 2).await?;
    api.wait_job_done(text(&job, "id")?, JOB_WAIT).await
}

/// Like `run_sql`, failing unless the job succeeded.
pub async fn run_sql_ok(api: &Api, catalog: &str, sql: &str) -> Result<Value> {
    let done = run_sql(api, catalog, sql).await?;
    ensure!(done["status"] == json!("succeeded"), "{sql}: {done}");
    Ok(done)
}

/// Registers a customer data plane with `identity`; returns its id.
pub async fn register_plane(tenant: &Tenant, identity: &str) -> Result<String> {
    let name = unique("plane").replace('_', "-");
    let (s, plane) = tenant.admin().register_data_plane(&name, identity).await?;
    ensure!(s == 201, "registerDataPlane {identity}: HTTP {s} {plane}");
    ensure!(plane["kind"] == json!("customer"), "{plane}");
    let agents = plane["agents"].as_array().cloned().unwrap_or_default();
    ensure!(
        field_values(&agents, "identity") == vec![identity.to_string()],
        "{plane}"
    );
    Ok(text(&plane, "id")?.to_string())
}

/// The agent entry of `identity` in the account's registrations.
pub async fn registered_agent(admin: &Api, identity: &str) -> Result<Option<Value>> {
    for plane in admin.data_plane_registrations().await? {
        let agents = plane["agents"].as_array().cloned().unwrap_or_default();
        if let Some(a) = agents
            .into_iter()
            .find(|a| a["identity"] == json!(identity))
        {
            return Ok(Some(a));
        }
    }
    Ok(None)
}

/// Waits until `identity`'s `connected` flag (listDataPlaneRegistrations)
/// is `connected`.
pub async fn wait_connected(admin: &Api, identity: &str, connected: bool) -> Result<Value> {
    let deadline = Instant::now() + AGENT_WAIT;
    loop {
        let agent = registered_agent(admin, identity).await?;
        if let Some(a) = &agent
            && a["connected"].as_bool().unwrap_or(false) == connected
        {
            return Ok(a.clone());
        }
        if Instant::now() > deadline {
            bail!("agent {identity} never got connected={connected}: {agent:?}");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Waits until `agent_id` shows on getDataPlanes of the calling account
/// (the open streams that serve it).
pub async fn wait_streaming(admin: &Api, agent_id: &str) -> Result<()> {
    let deadline = Instant::now() + AGENT_WAIT;
    loop {
        let planes = admin.get_ok("/1.0/lake/account/data-planes").await?;
        let agents = planes["agents"].as_array().cloned().unwrap_or_default();
        if field_values(&agents, "agent_id")
            .iter()
            .any(|a| a == agent_id)
        {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("agent {agent_id} never showed on getDataPlanes: {planes}");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Waits until each of `tables` (`<schema>.<table>` of the system catalog)
/// had an export commit after `after_ms`, as `admin` sees it.
pub async fn wait_exported(admin: &Api, tables: &[&str], after_ms: i64) -> Result<Value> {
    let deadline = Instant::now() + EXPORT_WAIT;
    loop {
        let state = admin.system_tables().await?;
        let done = tables.iter().all(|t| {
            table_state(&state, t)
                .and_then(|s| s["last_exported_at"].as_i64())
                .is_some_and(|at| at > after_ms)
        });
        if done {
            return Ok(state);
        }
        if Instant::now() > deadline {
            bail!("no export of {tables:?} after {after_ms} within {EXPORT_WAIT:?}: {state}");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// What the mode matrix's flow made in one account.
pub struct Smoke {
    pub workspace: String,
    pub sandbox: Sandbox,
    pub job: Value,
}

/// The mode matrix's flow: a workspace (on `data_plane_id` in hybrid) with
/// `owner` as MEMBER, a sandbox, a SQL job from that workspace that writes
/// and reads a table, and an export of both system tables that includes
/// the job.
/// An agent of the account's data plane must be running.
pub async fn smoke(tenant: &Tenant, data_plane_id: Option<&str>, owner: &str) -> Result<Smoke> {
    let workspace = workspace_name("e2esmoke");
    let ws_id = tenant
        .workspace(&workspace, data_plane_id, &[owner])
        .await?;
    let sandbox = tenant.sandbox(owner, &[]).await?;
    let api = tenant.user_in(owner, &workspace);
    let table = format!("lake.{}.{}", sandbox.schema, unique("t"));
    let sql = [
        format!("CREATE TABLE {table} (id INTEGER)"),
        format!("INSERT INTO {table} VALUES (1), (2), (3)"),
    ];
    for s in &sql {
        run_sql_ok(&api, &sandbox.catalog, s).await?;
    }
    let read = format!("SELECT id FROM {table} WHERE id > 1");
    let job = run_sql_ok(&api, &sandbox.catalog, &read).await?;
    ensure!(job["workspace_id"] == json!(ws_id), "{job}");
    ensure!(job["result"]["row_counts"] == json!([2]), "{job}");
    let finished = job["finished_at"].as_i64().context("finished_at")?;
    // An export after the 30 s export lag has passed the job's row.
    wait_exported(
        &tenant.admin(),
        &[AUDIT, JOB_RUNS],
        finished + EXPORT_LAG_MS,
    )
    .await?;
    Ok(Smoke {
        workspace,
        sandbox,
        job,
    })
}
