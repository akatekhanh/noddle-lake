//! Phase-5 mode matrix (architecture rollout.phase_5: "the tenancy tests run
//! in saas, hybrid and byoc"): the same short flow - create a workspace,
//! run a SQL job from it that writes and reads a table, see both system
//! tables exported past the job - for a saas account (managed agent-1), a
//! hybrid account (its own customer data plane and agent) and a byoc
//! account (its dedicated deployment and that deployment's agent).
//!
//! The system-table export is on in this binary, on the platform metastore
//! and on the byoc deployment.

use lake_e2e::harness::byoc::deployment;
use lake_e2e::harness::keys::run_agent;
use lake_e2e::harness::metastore::use_system_export;
use lake_e2e::harness::phase5::{register_plane, smoke};
use lake_e2e::harness::{AgentProcess, AgentSpec, Stack, exclusive};
use serde_json::json;

const OWNER: &str = "e2e_mode_owner";

fn export_stack() -> anyhow::Result<Stack> {
    use_system_export()?;
    Stack::up()
}

// covers("AC-TEN-02")
#[tokio::test]
async fn saas_account_flow() {
    let _serial = exclusive().await;
    let stack = export_stack().unwrap();
    let tenant = stack.create_account("saas", None).await.unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let run = smoke(&tenant, None, OWNER).await.unwrap();
    assert_eq!(run.job["claimed_by"], json!("agent-1"), "{}", run.job);
}

// covers("AC-TEN-05")
#[tokio::test]
async fn hybrid_account_flow() {
    let _serial = exclusive().await;
    let stack = export_stack().unwrap();
    let tenant = stack.create_account("hybrid", None).await.unwrap();
    let x = run_agent("mode-x");
    let plane = register_plane(&tenant, &x).await.unwrap();
    let _agent = AgentProcess::launch(&AgentSpec::customer(&x).unwrap()).unwrap();
    let run = smoke(&tenant, Some(&plane), OWNER).await.unwrap();
    assert_eq!(run.job["claimed_by"], json!(x), "{}", run.job);
}

// covers("AC-TEN-06")
#[tokio::test]
async fn byoc_account_flow() {
    let _serial = exclusive().await;
    export_stack().unwrap();
    let d = deployment().unwrap();
    let _agent = d.agent().unwrap();
    let run = smoke(&d.tenant, None, OWNER).await.unwrap();
    assert_eq!(run.job["claimed_by"], json!(d.agent_id), "{}", run.job);
}
