//! Phase-2 exit criteria for jobs (contracts/architecture.yaml#rollout.phase_2):
//! a submitted SQL job runs through lake-agent processes that dial out to the
//! metastore's agent stream over mTLS, as its run-as principal; a killed
//! agent's job returns to pending after its lease and a second agent finishes
//! it; the agent never listens on a port.

use lake_e2e::harness::metastore::LEASE_SECS;
use lake_e2e::harness::{AgentProcess, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::process::Command;
use std::time::{Duration, Instant};

const USER: &str = "e2e_agent_user";
const OUTSIDER: &str = "e2e_agent_outsider";

/// Seconds of DuckDB work that read nothing from the lake: long enough to
/// kill the agent while the job runs.
const SLOW_SQL: &str = "SELECT count(*) AS n FROM range(0, 6000000000) t(i) WHERE hash(i) % 7 = 0";

fn status(job: &Value) -> &str {
    job["status"].as_str().unwrap_or_default()
}

/// Agents whose log shows they claimed `job_id`.
fn claimers<'a>(agents: &'a [AgentProcess], job_id: &str) -> Vec<&'a str> {
    let mut ids = Vec::new();
    for agent in agents {
        let log = agent.log();
        if log
            .lines()
            .any(|l| l.contains("job claimed") && l.contains(job_id))
        {
            ids.push(agent.id.as_str());
        }
    }
    ids
}

// covers("AC-JOB-01")
#[tokio::test]
async fn sql_job_runs_through_an_agent_as_its_run_as_principal() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let sb = stack.sandbox(USER, &[]).await.unwrap();
    let table = format!("lake.{}.{}", sb.schema, unique("t"));
    stack
        .worker(&sb.catalog, USER)
        .unwrap()
        .sql(&format!("CREATE TABLE {table} (id INTEGER)"))
        .run()
        .unwrap()
        .expect_ok();
    let agents = [
        AgentProcess::start("agent-1").unwrap(),
        AgentProcess::start("agent-2").unwrap(),
    ];

    let insert = format!("INSERT INTO {table} VALUES (1), (2)");
    let api = stack.user(USER);
    let job = api.submit_sql_job(&sb.catalog, &insert, 3).await.unwrap();
    assert_eq!(
        status(&job),
        "pending",
        "P-PLANE-01: recorded, not run inline"
    );
    let id = job["id"].as_str().unwrap();
    let done = api
        .wait_job_done(id, Duration::from_secs(120))
        .await
        .unwrap();
    assert_eq!(status(&done), "succeeded", "{done}");
    assert_eq!(done["run_as"], json!(USER));
    assert_eq!(done["attempt"], json!(1));
    assert_eq!(
        claimers(&agents, id).len(),
        1,
        "AC-JOB-01: one agent ran it"
    );

    let rows = stack
        .worker(&sb.catalog, USER)
        .unwrap()
        .sql(&format!("SELECT count(*) AS n FROM {table}"))
        .run()
        .unwrap()
        .expect_ok();
    assert_eq!(rows.rows(0), vec![&json!({"n": 2})]);

    // The same SQL as a principal without MODIFY fails: the job acts as its
    // run-as principal, not as the agent.
    let outsider = stack.user(OUTSIDER);
    let job = outsider
        .submit_sql_job(&sb.catalog, &insert, 1)
        .await
        .unwrap();
    let id = job["id"].as_str().unwrap();
    let done = outsider
        .wait_job_done(id, Duration::from_secs(120))
        .await
        .unwrap();
    assert_eq!(status(&done), "failed", "{done}");
    assert_eq!(done["run_as"], json!(OUTSIDER));
}

// covers("AC-JOB-03")
#[tokio::test]
async fn killed_agents_job_returns_to_pending_and_a_second_agent_finishes_it() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let sb = stack.sandbox(USER, &[]).await.unwrap();
    let api = stack.user(USER);
    let mut first = AgentProcess::start("agent-1").unwrap();
    let job = api.submit_sql_job(&sb.catalog, SLOW_SQL, 3).await.unwrap();
    let id = job["id"].as_str().unwrap().to_string();

    let running = api
        .wait_job(&id, Duration::from_secs(60), |j| status(j) == "running")
        .await
        .unwrap();
    assert_eq!(running["claimed_by"], json!("agent-1"), "{running}");
    assert_eq!(running["attempt"], json!(1));
    first.kill();

    let lease = Duration::from_secs(LEASE_SECS * 4 + 10);
    let pending = api
        .wait_job(&id, lease, |j| status(j) == "pending")
        .await
        .unwrap();
    assert_eq!(
        pending["attempt"],
        json!(1),
        "attempt count kept: {pending}"
    );
    assert_eq!(pending["claimed_by"], Value::Null);

    let _second = AgentProcess::start("agent-2").unwrap();
    let done = api
        .wait_job_done(&id, Duration::from_secs(240))
        .await
        .unwrap();
    assert_eq!(status(&done), "succeeded", "{done}");
    assert_eq!(done["claimed_by"], json!("agent-2"));
    assert_eq!(done["attempt"], json!(2));
}

/// Internet sockets of a process, one `lsof` line each (header dropped).
fn sockets(pid: u32) -> anyhow::Result<Vec<String>> {
    let out = Command::new("lsof")
        .args(["-nP", "-a", "-p", &pid.to_string(), "-i"])
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(text.lines().skip(1).map(str::to_string).collect())
}

// covers("AC-BOUND-01")
#[tokio::test]
async fn the_agent_dials_out_and_opens_no_listening_socket() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let agent = AgentProcess::start("agent-1").unwrap();
    let pid = agent.pid().unwrap();
    let port = lake_e2e::harness::metastore::agent_listen(&stack.storage.env);
    let port = port.rsplit(':').next().unwrap().to_string();

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut lines = sockets(pid).unwrap();
    while !lines
        .iter()
        .any(|l| l.contains(&format!(":{port} (ESTABLISHED)")))
    {
        assert!(
            Instant::now() < deadline,
            "agent never connected out: {lines:?}\n{}",
            agent.log()
        );
        std::thread::sleep(Duration::from_millis(200));
        lines = sockets(pid).unwrap();
    }
    for line in &lines {
        assert!(!line.contains("LISTEN"), "agent listens: {line}");
        assert!(line.contains("TCP"), "agent holds a non-TCP socket: {line}");
        assert!(
            line.contains("->"),
            "agent socket is not an outbound connection: {line}"
        );
    }
}
