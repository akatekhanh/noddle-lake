//! Phase-3 exit criteria for hybrid (contracts/architecture.yaml#rollout.phase_3):
//! the metastore runs with no S3 or STS setting at all. It signs storage
//! grants and relays Iceberg metadata writes over the agent's own stream;
//! the agent mints credentials behind its loopback catalog proxy. SQL jobs
//! and marts work unchanged, external engines get no credentials, the
//! metastore never connects to object storage, ClickHouse or OLTP Postgres,
//! and the agent listens on loopback only.

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::gateway::{json_body, query};
use lake_e2e::harness::metastore::{self, use_hybrid};
use lake_e2e::harness::sockets::{connections_to, inet_sockets, non_loopback_listeners};
use lake_e2e::harness::{AgentProcess, Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const OWNER: &str = "e2e_hybrid_owner";

fn hybrid_stack() -> Result<Stack> {
    use_hybrid()?;
    Stack::up()
}

type Lines = Arc<Mutex<Vec<String>>>;

/// Samples a process's sockets every 100 ms until finished.
struct Sampler {
    stop: Arc<AtomicBool>,
    seen: Lines,
    thread: JoinHandle<()>,
}

impl Sampler {
    fn start(pid: u32) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let seen: Lines = Arc::new(Mutex::new(Vec::new()));
        let (flag, log) = (stop.clone(), seen.clone());
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                let lines = inet_sockets(pid).unwrap_or_default();
                log.lock().unwrap_or_else(|e| e.into_inner()).extend(lines);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Self { stop, seen, thread }
    }

    fn finish(self) -> Vec<String> {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.join();
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The port of an `http://host:port` URL.
fn port_of(url: &str) -> Result<u16> {
    let port = url.trim_end_matches('/').rsplit(':').next();
    port.and_then(|p| p.parse().ok())
        .with_context(|| format!("no port in {url}"))
}

/// Object storage, ClickHouse and OLTP Postgres: the data plane's stores.
fn data_plane_ports(stack: &Stack) -> Result<Vec<(&'static str, u16)>> {
    let env = &stack.storage.env;
    Ok(vec![
        ("object storage", port_of(&env.s3_endpoint())?),
        ("ClickHouse", port_of(&env.clickhouse_url())?),
        ("OLTP Postgres", env.or("LAKE_OLTP_PORT", "5443").parse()?),
    ])
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("no {key} in {value}"))
}

/// Runs `sql` as a job of OWNER and returns the finished job.
async fn run_job(stack: &Stack, sb: &Sandbox, sql: &str) -> Result<Value> {
    let api = stack.user(OWNER);
    let job = api.submit_sql_job(&sb.catalog, sql, 2).await?;
    let done = api
        .wait_job_done(text(&job, "id")?, Duration::from_secs(180))
        .await?;
    ensure!(done["status"] == json!("succeeded"), "{sql}: {done}");
    Ok(done)
}

/// A lake table written by jobs only: createTable relays its metadata.
async fn job_table(stack: &Stack, sb: &Sandbox) -> Result<String> {
    let name = unique("orders");
    let table = format!("lake.{}.{name}", sb.schema);
    let create = format!("CREATE TABLE {table} (id INTEGER, v VARCHAR)");
    run_job(stack, sb, &create).await?;
    let insert = format!("INSERT INTO {table} VALUES (1, 'a'), (2, 'b'), (3, NULL)");
    run_job(stack, sb, &insert).await?;
    Ok(format!("{}.{}.{name}", sb.catalog, sb.schema))
}

/// `line` without terminal color sequences (ESC [ ... m).
fn without_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        for skipped in chars.by_ref() {
            if skipped == 'm' {
                break;
            }
        }
    }
    out
}

/// Locations the agent wrote for the metastore's relay (from its log).
fn relayed_locations(agent: &AgentProcess) -> Vec<String> {
    let mut found = Vec::new();
    for line in agent.log().lines() {
        let line = without_ansi(line);
        if !line.contains("relayed metadata write") {
            continue;
        }
        let Some((_, rest)) = line.split_once("location=") else {
            continue;
        };
        let location = rest.split_whitespace().next().unwrap_or_default();
        found.push(location.trim_matches('"').to_string());
    }
    found
}

/// Every relayed file is Iceberg table metadata JSON (M1): no manifest
/// entries, no column statistics.
async fn check_relayed_m1(stack: &Stack, locations: &[String]) -> Result<()> {
    ensure!(!locations.is_empty(), "nothing was relayed");
    let bucket = &stack.storage.bucket;
    for location in locations {
        ensure!(location.ends_with(".metadata.json"), "{location}");
        let key = location.trim_start_matches(&format!("s3://{bucket}/"));
        let object = stack.storage.root.get_object(bucket, key).await?;
        ensure!(object.ok(), "{location}: HTTP {}", object.status);
        let metadata: Value = serde_json::from_slice(&object.body)?;
        ensure!(metadata.get("format-version").is_some(), "{location}");
        let body = object.text();
        for m2 in [
            "lower_bounds",
            "upper_bounds",
            "value_counts",
            "column_sizes",
            "data_file",
        ] {
            ensure!(!body.contains(m2), "{location} carries {m2}");
        }
    }
    Ok(())
}

/// Serves the table as a mart and queries it through the gateway.
async fn served_rows(stack: &Stack, full_name: &str) -> Result<Value> {
    let api = stack.user(OWNER);
    let mart = api.create_mart(&unique("mart"), full_name).await?;
    let job = api
        .wait_job_done(text(&mart, "last_job_id")?, Duration::from_secs(180))
        .await?;
    ensure!(job["status"] == json!("succeeded"), "serve copy: {job}");
    let token = api.data_token().await?;
    let sql = format!(
        "SELECT id, v FROM {} ORDER BY id",
        text(&mart, "target_table")?
    );
    let (status, body) = query(&stack.gateway()?, text(&token, "token")?, &sql).await?;
    ensure!(status == 200, "{body}");
    Ok(json_body(&body)["rows"].clone())
}

// covers("AC-HYB-01")
// covers("AC-BOUND-01")
#[tokio::test]
async fn jobs_and_marts_work_while_the_metastore_holds_no_storage_credential() {
    let _serial = exclusive().await;
    let stack = hybrid_stack().unwrap();
    let sampler = Sampler::start(metastore::pid().unwrap());
    let agent = AgentProcess::start("agent-1").unwrap();
    let sb = stack.sandbox(OWNER, &[]).await.unwrap();

    let full_name = job_table(&stack, &sb).await.unwrap();
    let table = format!("lake.{}", full_name.split_once('.').unwrap().1);
    let select = format!("SELECT id FROM {table} WHERE id >= 2");
    let read = run_job(&stack, &sb, &select).await.unwrap();
    assert_eq!(read["result"]["row_counts"], json!([2]), "{read}");
    let rows = served_rows(&stack, &full_name).await.unwrap();
    assert_eq!(rows, json!([[1, "a"], [2, "b"], [3, null]]));

    let log = agent.log();
    assert!(
        log.contains("storage grant swapped"),
        "the proxy minted nothing:\n{log}"
    );
    check_relayed_m1(&stack, &relayed_locations(&agent))
        .await
        .unwrap();

    let seen = sampler.finish();
    assert!(
        !seen.is_empty(),
        "the metastore's sockets were never sampled"
    );
    for (store, port) in data_plane_ports(&stack).unwrap() {
        let hits = connections_to(&seen, port);
        assert!(
            hits.is_empty(),
            "the metastore connected to {store}: {hits:?}"
        );
    }
}

// covers("AC-HYB-01")
#[tokio::test]
async fn external_engines_get_no_credentials_and_jobs_get_only_a_grant() {
    let _serial = exclusive().await;
    let stack = hybrid_stack().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let sb = stack
        .sandbox(OWNER, &["EXTERNAL USE SCHEMA"])
        .await
        .unwrap();
    let full_name = job_table(&stack, &sb).await.unwrap();
    let engine = stack.user(OWNER);
    let (status, table) = engine.get_table(&full_name).await.unwrap();
    assert_eq!(status, 200, "{table}");
    let table_id = table["table_id"].as_str().unwrap();

    let (status, body) = engine.table_credentials(table_id, "READ").await.unwrap();
    assert_eq!(status, 403, "{body}");
    assert!(body.to_string().contains("data plane"), "{body}");
    let name = full_name.rsplit('.').next().unwrap();
    let (status, body) = engine
        .load_table(&sb.catalog, &sb.schema, name)
        .await
        .unwrap();
    assert_eq!(status, 403, "{body}");

    // A platform job asking the metastore directly gets a signed grant: no key.
    let (status, body) = stack
        .job(OWNER)
        .table_credentials(table_id, "READ")
        .await
        .unwrap();
    assert_eq!(status, 200, "{body}");
    assert!(body["noddle.storage-grant"].is_string(), "{body}");
    let text = body.to_string();
    for key in ["access_key_id", "secret_access_key", "session_token"] {
        assert!(
            !text.contains(key),
            "the control plane vended {key}: {body}"
        );
    }
}

// covers("AC-BOUND-01")
#[tokio::test]
async fn the_hybrid_agent_listens_on_loopback_only() {
    let _serial = exclusive().await;
    let _stack = hybrid_stack().unwrap();
    let agent = AgentProcess::start("agent-1").unwrap();
    let pid = agent.pid().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let mut lines = inet_sockets(pid).unwrap();
    while !(lines.iter().any(|l| l.contains("(LISTEN)"))
        && lines.iter().any(|l| l.contains("(ESTABLISHED)")))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "agent never came up: {lines:?}\n{}",
            agent.log()
        );
        std::thread::sleep(Duration::from_millis(200));
        lines = inet_sockets(pid).unwrap();
    }
    assert!(
        non_loopback_listeners(&lines).is_empty(),
        "agent listens beyond loopback: {lines:?}"
    );
    let listening: Vec<&String> = lines.iter().filter(|l| l.contains("(LISTEN)")).collect();
    assert_eq!(
        listening.len(),
        1,
        "only the catalog proxy listens: {lines:?}"
    );
}
