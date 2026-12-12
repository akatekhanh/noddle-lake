//! Phase-5 exit criterion AC-TEN-05 and the R-11 fix (business-spec
//! tenancy.data_planes): on the saas e2e metastore, a hybrid account
//! registers a customer data plane with agent identity X and creates a
//! workspace on it. Its jobs run only on X while agent-1 of the managed
//! plane is connected and idle, and the bootstrap account's jobs never
//! reach X. An unregistered agent and a revoked one are refused - on
//! connect and, for an agent revoked while connected, at once - and an
//! agent revoked mid-run loses its job back to pending after the lease.
//!
//! Agent identities are new each run (`keys::run_agent`): identities are
//! platform-unique and a revoked one is never accepted again.

use anyhow::{Result, ensure};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::keys::run_agent;
use lake_e2e::harness::metastore::LEASE_SECS;
use lake_e2e::harness::phase5::{
    register_plane, registered_agent, run_sql_ok, text, wait_connected, wait_streaming,
};
use lake_e2e::harness::tenancy::{Tenant, ensure_error, field_values, hidden, workspace_name};
use lake_e2e::harness::{AgentProcess, AgentSpec, Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::Duration;

const OWNER: &str = "e2e_plane_owner";
/// DuckDB work that reads nothing from the lake and runs long (phase2_jobs).
const SLOW_SQL: &str = "SELECT count(*) AS n FROM range(0, 6000000000) t(i) WHERE hash(i) % 7 = 0";
/// How long a job must stay unclaimed to count as "not offered".
const UNCLAIMED: Duration = Duration::from_secs(LEASE_SECS * 2 + 6);

/// A hybrid account with a customer plane (first agent `x`) and a
/// workspace on it where OWNER can run jobs.
struct Hybrid {
    tenant: Tenant,
    plane: String,
    ws_name: String,
    sb: Sandbox,
}

impl Hybrid {
    fn owner(&self) -> Api {
        self.tenant.user_in(OWNER, &self.ws_name)
    }
}

async fn hybrid(stack: &Stack, x: &str) -> Result<Hybrid> {
    let tenant = stack.create_account("hybrid", None).await?;
    let plane = register_plane(&tenant, x).await?;
    let ws_name = workspace_name("e2eplane");
    tenant.workspace(&ws_name, Some(&plane), &[OWNER]).await?;
    let sb = tenant.sandbox(OWNER, &[]).await?;
    Ok(Hybrid {
        tenant,
        plane,
        ws_name,
        sb,
    })
}

fn customer(id: &str) -> Result<AgentProcess> {
    AgentProcess::launch(&AgentSpec::customer(id)?)
}

fn claimed_in_log(agent: &AgentProcess, job_id: &str) -> bool {
    agent
        .log()
        .lines()
        .any(|l| l.contains("job claimed") && l.contains(job_id))
}

/// The job stays pending and unclaimed for UNCLAIMED.
async fn stays_pending(api: &Api, job_id: &str) -> Result<()> {
    let deadline = std::time::Instant::now() + UNCLAIMED;
    while std::time::Instant::now() < deadline {
        let job = api.get_job(job_id).await?;
        ensure!(
            job["status"] == json!("pending") && job["claimed_by"].is_null(),
            "the job was offered: {job}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(())
}

async fn submit(api: &Api, catalog: &str, sql: &str) -> Result<String> {
    let job = api.submit_sql_job(catalog, sql, 3).await?;
    Ok(text(&job, "id")?.to_string())
}

// covers("AC-TEN-05")
#[tokio::test]
async fn registration_rules_hold() {
    let stack = Stack::up().unwrap();
    let x = run_agent("reg-x");
    let h = hybrid(&stack, &x).await.unwrap();
    let admin = h.tenant.admin();
    // The account sees its own plane only, with X not revoked.
    let planes = admin.data_plane_registrations().await.unwrap();
    assert_eq!(
        field_values(&planes, "id"),
        vec![h.plane.clone()],
        "{planes:?}"
    );
    let agent = registered_agent(&admin, &x).await.unwrap().unwrap();
    assert_eq!(agent["revoked"], json!(false), "{agent}");

    let taken = [x.as_str(), "agent-1"];
    for identity in taken {
        let reply = admin
            .register_data_plane(&unique("p").replace('_', "-"), identity)
            .await;
        ensure_error(identity, &reply.unwrap(), 409, "ALREADY_EXISTS").unwrap();
    }
    let reply = admin.try_create_workspace(json!({ "name": workspace_name("e2enoplane") }));
    ensure_error(
        "no data_plane_id",
        &reply.await.unwrap(),
        400,
        "INVALID_PARAMETER_VALUE",
    )
    .unwrap();

    // A saas account registers no data plane and cannot use H's.
    let saas = stack.create_account("saas", None).await.unwrap();
    let reply = saas
        .admin()
        .register_data_plane("e2e-plane", &run_agent("reg-s"))
        .await;
    ensure_error("saas", &reply.unwrap(), 400, "INVALID_PARAMETER_VALUE").unwrap();
    let body = json!({ "name": workspace_name("e2eforeign"), "data_plane_id": h.plane });
    let (s, v) = saas.admin().try_create_workspace(body).await.unwrap();
    assert!(s == 400 || hidden(s, &v), "{s} {v}");
    let theirs = saas.admin().data_plane_registrations().await.unwrap();
    assert!(
        !field_values(&theirs, "id").contains(&h.plane),
        "{theirs:?}"
    );
}

// covers("AC-TEN-05")
#[tokio::test]
async fn jobs_run_only_on_the_agents_of_their_workspaces_data_plane() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let x = run_agent("run-x");
    let h = hybrid(&stack, &x).await.unwrap();
    let managed = AgentProcess::start("agent-1").unwrap();
    let agent_x = customer(&x).unwrap();
    wait_connected(&h.tenant.admin(), &x, true).await.unwrap();
    wait_streaming(&stack.account_admin(), "agent-1")
        .await
        .unwrap();

    let table = format!("lake.{}.{}", h.sb.schema, unique("t"));
    let mut ids: Vec<Value> = Vec::new();
    for sql in [
        format!("CREATE TABLE {table} (id INTEGER)"),
        format!("INSERT INTO {table} VALUES (1), (2)"),
        format!("SELECT id FROM {table}"),
    ] {
        let done = run_sql_ok(&h.owner(), &h.sb.catalog, &sql).await.unwrap();
        assert_eq!(done["claimed_by"], json!(x), "{done}");
        ids.push(done["id"].clone());
    }
    for id in &ids {
        let id = id.as_str().unwrap();
        assert!(!claimed_in_log(&managed, id), "agent-1 claimed {id}");
        assert!(claimed_in_log(&agent_x, id), "X did not log {id}");
    }

    // The bootstrap account's job goes to the managed plane, never to X.
    let user = unique("e2e_plane_saas");
    let sb = stack.sandbox(&user, &[]).await.unwrap();
    let done = run_sql_ok(&stack.user(&user), &sb.catalog, "SELECT 1 AS one")
        .await
        .unwrap();
    assert_eq!(done["claimed_by"], json!("agent-1"), "{done}");
    assert!(!claimed_in_log(&agent_x, done["id"].as_str().unwrap()));
}

/// Revoked while connected: the stream closes and stays refused. While
/// registered, Z may legitimately run the waiting job, so the refusal is
/// checked on a job submitted after the revocation (returned).
async fn revoked_while_connected(h: &Hybrid, z: &str) -> Result<String> {
    let admin = h.tenant.admin();
    admin.update_plane_agents(&h.plane, &[z], &[]).await?;
    let agent_z = customer(z)?;
    wait_connected(&admin, z, true).await?;
    let (s, v) = admin.update_plane_agents(&h.plane, &[], &[z]).await?;
    ensure!(s == 200, "revoking {z}: {s} {v}");
    wait_connected(&admin, z, false).await?;
    let late = submit(&h.owner(), &h.sb.catalog, "SELECT 2 AS two").await?;
    stays_pending(&h.owner(), &late).await?;
    drop(agent_z);
    Ok(late)
}

// covers("AC-TEN-05")
#[tokio::test]
async fn unregistered_and_revoked_agents_are_refused() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let (x, y, z) = (run_agent("ref-x"), run_agent("ref-y"), run_agent("ref-z"));
    let h = hybrid(&stack, &x).await.unwrap();
    let admin = h.tenant.admin();
    let job = submit(&h.owner(), &h.sb.catalog, "SELECT 1 AS one")
        .await
        .unwrap();

    // An identity the CA signed but nobody registered.
    let stranger = customer(&run_agent("ref-stranger")).unwrap();
    stays_pending(&h.owner(), &job).await.unwrap();
    drop(stranger);

    // Revoked before it ever connected: refused on connect.
    let (s, v) = admin
        .update_plane_agents(&h.plane, &[&y], &[])
        .await
        .unwrap();
    assert_eq!(s, 200, "{v}");
    let (s, v) = admin
        .update_plane_agents(&h.plane, &[], &[&y])
        .await
        .unwrap();
    assert_eq!(s, 200, "{v}");
    let revoked = registered_agent(&admin, &y).await.unwrap().unwrap();
    assert_eq!(revoked["revoked"], json!(true), "{revoked}");
    let agent_y = customer(&y).unwrap();
    stays_pending(&h.owner(), &job).await.unwrap();
    drop(agent_y);
    let (s, v) = admin
        .update_plane_agents(&h.plane, &[&y], &[])
        .await
        .unwrap();
    assert!(s >= 400, "a revoked identity was accepted again: {s} {v}");

    let late = revoked_while_connected(&h, &z).await.unwrap();

    // The jobs were waiting, not lost: X runs what Z did not.
    let _agent_x = customer(&x).unwrap();
    for id in [&job, &late] {
        let done = h
            .owner()
            .wait_job_done(id, Duration::from_secs(180))
            .await
            .unwrap();
        assert_eq!(done["status"], json!("succeeded"), "{done}");
        let by_z_while_registered = id == &job && done["claimed_by"] == json!(z);
        assert!(
            done["claimed_by"] == json!(x) || by_z_while_registered,
            "{done}"
        );
    }
}

// covers("AC-TEN-05")
#[tokio::test]
async fn revoking_an_agent_mid_run_returns_its_job_to_pending_after_the_lease() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let (x, y) = (run_agent("mid-x"), run_agent("mid-y"));
    let h = hybrid(&stack, &x).await.unwrap();
    let admin = h.tenant.admin();
    admin
        .update_plane_agents(&h.plane, &[&y], &[])
        .await
        .unwrap();
    let _agent_y = customer(&y).unwrap();
    let job = submit(&h.owner(), &h.sb.catalog, SLOW_SQL).await.unwrap();
    let running = h
        .owner()
        .wait_job(&job, Duration::from_secs(60), |j| {
            j["status"] == json!("running")
        })
        .await
        .unwrap();
    assert_eq!(running["claimed_by"], json!(y), "{running}");

    let (s, v) = admin
        .update_plane_agents(&h.plane, &[], &[&y])
        .await
        .unwrap();
    assert_eq!(s, 200, "{v}");
    let lease = Duration::from_secs(LEASE_SECS * 4 + 10);
    let pending = h
        .owner()
        .wait_job(&job, lease, |j| j["status"] == json!("pending"))
        .await
        .unwrap();
    assert_eq!(pending["claimed_by"], Value::Null, "{pending}");
    assert_eq!(pending["attempt"], json!(1), "{pending}");
    let state = registered_agent(&admin, &y).await.unwrap().unwrap();
    assert_eq!(state["revoked"], json!(true), "{state}");
    assert_ne!(state["connected"], json!(true), "{state}");

    // X, still registered, takes the job over; then it is cancelled.
    let _agent_x = customer(&x).unwrap();
    let again = h
        .owner()
        .wait_job(&job, Duration::from_secs(60), |j| {
            j["status"] == json!("running")
        })
        .await
        .unwrap();
    assert_eq!(again["claimed_by"], json!(x), "{again}");
    let path = format!("/1.0/lake/jobs/{job}/cancel");
    let (s, v) = h.owner().call("POST", &path, None, &[]).await.unwrap();
    assert_eq!(s, 200, "{v}");
}
