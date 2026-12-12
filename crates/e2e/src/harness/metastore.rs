//! The metastore under test: reused via `LAKE_E2E_METASTORE_URL`, otherwise
//! one `lake-metastore` per test binary on `LAKE_E2E_PORT` (default 8481),
//! killed by a shell watchdog when the test process exits. A test binary
//! that calls `use_hybrid` first gets a hybrid metastore: no S3 or STS
//! setting reaches it, and its agents hold the storage identities. It keeps
//! its records in its own database (`database`), never the dev metastore's.
//!
//! The system-table export (rollout.phase_4) is off unless the test binary
//! calls `use_system_export` first: agents of the other binaries would
//! otherwise claim export jobs in the middle of tests that kill agents or
//! inject agent faults, and binaries without an agent would leave export
//! jobs pending. The setting is always passed explicitly, so a value in the
//! test process's own environment (e.g. a sourced .env) never leaks in.
//!
//! Phase 5: this metastore is also the platform plane (LAKE_PLATFORM_ADMINS)
//! and registers agent-1 and agent-2 as the managed data plane
//! (LAKE_MANAGED_AGENTS). A saas one also gets the grant signing key, for
//! the hybrid accounts tests create on it.

use super::build::{Profile, binary, target_dir};
use super::database;
use super::env::Env;
use super::keys;
use anyhow::{Context, Result, bail};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Env the metastore reads (shared interface); passed through from .env.
pub(crate) const PASS_THROUGH: &[&str] = &[
    "LAKE_OPENFGA_URL",
    "LAKE_S3_BUCKET",
    "LAKE_METASTORE_ADMINS",
    "LAKE_ACCOUNT_ADMINS",
    "LAKE_ACCOUNT_NAME",
    "RUST_LOG",
];

/// The managed data plane's agents (LAKE_MANAGED_AGENTS, phase 5): the dev
/// set's agents every phase-1..4 test starts.
pub const MANAGED_AGENTS: &str = "agent-1,agent-2";

/// Name of the platform admin of the e2e metastore (LAKE_PLATFORM_ADMINS:
/// its first name, else `e2e_platform_admin`).
pub fn platform_admin(env: &Env) -> String {
    let list = env.or("LAKE_PLATFORM_ADMINS", "e2e_platform_admin");
    let first = super::first_of(&list);
    if first.is_empty() {
        "e2e_platform_admin".to_string()
    } else {
        first
    }
}

/// Storage settings: a saas metastore gets them, a hybrid one never does
/// (not even through the inherited environment).
pub(crate) const STORAGE_VARS: &[&str] = &[
    "LAKE_S3_ENDPOINT",
    "LAKE_S3_REGION",
    "LAKE_S3_BUCKET",
    "LAKE_S3_ACCESS_KEY",
    "LAKE_S3_SECRET_KEY",
    "LAKE_STS_ENDPOINT",
    "LAKE_STS_ACCESS_KEY",
    "LAKE_STS_SECRET_KEY",
    "LAKE_STS_ROLE_ARN",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
];

/// Deployment mode of this test binary's processes (ADR-002).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Saas,
    Hybrid,
}

static MODE: OnceLock<Mode> = OnceLock::new();

/// Makes this test binary's metastore and agents hybrid. Call it before the
/// first `Stack::up()`; it fails when the metastore already runs as saas.
pub fn use_hybrid() -> Result<()> {
    let mode = *MODE.get_or_init(|| Mode::Hybrid);
    if mode != Mode::Hybrid {
        bail!("the metastore of this test binary already runs as saas");
    }
    Ok(())
}

/// The mode of this test binary (saas unless `use_hybrid` came first).
pub fn mode() -> Mode {
    *MODE.get_or_init(|| Mode::Saas)
}

/// Seconds between system-table exports in a binary that called
/// `use_system_export`: short, so a row reaches its table soon after the
/// export lag (30 s, not configurable).
pub const SYSTEM_EXPORT_SECS: u64 = 2;

static SYSTEM_EXPORT: OnceLock<u64> = OnceLock::new();

/// Turns the system-table export on (every SYSTEM_EXPORT_SECS) for this
/// test binary's metastore. Call it before the first `Stack::up()`; it fails
/// when the metastore already runs with the export off.
pub fn use_system_export() -> Result<()> {
    let secs = *SYSTEM_EXPORT.get_or_init(|| SYSTEM_EXPORT_SECS);
    if secs != SYSTEM_EXPORT_SECS {
        bail!("the metastore of this test binary already runs with the system export off");
    }
    Ok(())
}

/// LAKE_SYSTEM_EXPORT_INTERVAL_SECS of this binary's metastore (0 = off).
pub fn system_export_secs() -> u64 {
    *SYSTEM_EXPORT.get_or_init(|| 0)
}

/// Lease of agent jobs under test: short, so AC-JOB-03 does not wait long.
pub const LEASE_SECS: u64 = 6;

/// The agent stream server (gRPC, mTLS) of the metastore under test.
pub fn agent_listen(env: &Env) -> String {
    format!("127.0.0.1:{}", env.or("LAKE_E2E_AGENT_PORT", "8491"))
}

/// Where the gateway under test listens (the metastore hands it out).
pub fn gateway_listen(env: &Env) -> String {
    format!("127.0.0.1:{}", env.or("LAKE_E2E_GATEWAY_PORT", "8486"))
}

/// Agent server, token keys and lease (phase 2).
fn phase_two_env(cmd: &mut Command, env: &Env) -> Result<()> {
    let pki = keys::pki()?;
    let keys = keys::keys();
    cmd.env("LAKE_AGENT_LISTEN", agent_listen(env))
        .env("LAKE_AGENT_SERVER_TLS_CA", pki.file("ca.pem"))
        .env("LAKE_AGENT_SERVER_TLS_CERT", pki.file("server.pem"))
        .env("LAKE_AGENT_SERVER_TLS_KEY", pki.file("server-key.pem"))
        .env("LAKE_AGENT_LEASE_SECS", LEASE_SECS.to_string())
        .env("LAKE_TOKEN_KEY", &keys.token_key)
        .env("LAKE_DATA_TOKEN_KEY", &keys.data_token_key)
        .env(
            "LAKE_GATEWAY_URL",
            format!("http://{}", gateway_listen(env)),
        )
        .env(
            "LAKE_AI_GATEWAY_URL",
            format!("http://{}", super::gateway::ai_listen(env)),
        );
    Ok(())
}

/// Storage identities (saas) or the grant signing key (hybrid).
fn storage_env(cmd: &mut Command, env: &Env) -> Result<()> {
    match mode() {
        Mode::Saas => {
            for key in STORAGE_VARS {
                if let Some(v) = env.opt(key) {
                    cmd.env(key, v);
                }
            }
            // A saas process serves hybrid accounts too (phase 5): their
            // tables get signed grants, never credentials.
            cmd.env("LAKE_DEPLOYMENT_MODE", "saas").env(
                "LAKE_GRANT_SIGNING_KEY",
                keys::pki()?.file("grant-signing-key.pem"),
            );
        }
        Mode::Hybrid => {
            for key in STORAGE_VARS {
                cmd.env_remove(key);
            }
            cmd.env("LAKE_DEPLOYMENT_MODE", "hybrid").env(
                "LAKE_GRANT_SIGNING_KEY",
                keys::pki()?.file("grant-signing-key.pem"),
            );
        }
    }
    Ok(())
}

/// Base URL of the metastore (started once per test binary).
pub fn url() -> Result<String> {
    static URL: OnceLock<Result<String, String>> = OnceLock::new();
    URL.get_or_init(|| start().map_err(|e| format!("{e:#}")))
        .clone()
        .map_err(anyhow::Error::msg)
}

/// Process id of the metastore this test binary started.
pub fn pid() -> Result<u32> {
    url()?;
    let file = target_dir()?.join("lake-metastore-e2e.pid");
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        if let Ok(pid) = text.trim().parse() {
            return Ok(pid);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!("no metastore pid in {}", file.display())
}

/// LAKE_E2E_METASTORE_URL, a metastore to reuse; never the dev one (guard:
/// e2e tests do not write into the records the console shows).
fn reused(env: &Env) -> Result<Option<String>> {
    let Some(url) = env.opt("LAKE_E2E_METASTORE_URL") else {
        return Ok(None);
    };
    let url = url.trim_end_matches('/').to_string();
    if url.ends_with(&format!(":{}", env.or("LAKE_METASTORE_PORT", "8480"))) {
        bail!("LAKE_E2E_METASTORE_URL is the dev metastore; e2e tests never write into it");
    }
    Ok(Some(url))
}

fn start() -> Result<String> {
    let env = Env::load();
    if let Some(url) = reused(&env)? {
        return Ok(url);
    }
    let addr = format!("127.0.0.1:{}", env.or("LAKE_E2E_PORT", "8481"));
    // The previous test binary's watchdog may still be stopping its metastore.
    let freed = Instant::now() + Duration::from_secs(5);
    while std::net::TcpStream::connect(&addr).is_ok() && Instant::now() < freed {
        std::thread::sleep(Duration::from_millis(100));
    }
    if std::net::TcpStream::connect(&addr).is_ok() {
        bail!("{addr} is busy; stop it or set LAKE_E2E_METASTORE_URL / LAKE_E2E_PORT");
    }
    let bin = binary(
        "lake-metastore",
        "lake-metastore",
        "LAKE_METASTORE_BIN",
        Profile::Test,
    )?;
    let log = target_dir()?.join("lake-metastore-e2e.log");
    let pid_file = log.with_extension("pid");
    let _ = std::fs::remove_file(&pid_file);
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(r#""$0" > "$1" 2>&1 & child=$!; echo $child > "$3"; trap 'kill $child 2>/dev/null' EXIT; while kill -0 "$2" 2>/dev/null && kill -0 $child 2>/dev/null; do sleep 0.3; done"#)
        .arg(&bin)
        .arg(&log)
        .arg(std::process::id().to_string())
        .arg(&pid_file)
        .stdin(Stdio::null());
    for key in PASS_THROUGH {
        if let Some(v) = env.opt(key) {
            cmd.env(key, v);
        }
    }
    storage_env(&mut cmd, &env)?;
    cmd.envs(database::service_env(&env, &database::ensure(&env)?)?)
        .env("LAKE_DEV_AUTH", "1")
        .env("LAKE_LISTEN", &addr)
        .env("LAKE_PLATFORM_ADMINS", platform_admin(&env))
        .env("LAKE_MANAGED_AGENTS", MANAGED_AGENTS)
        .env(
            "LAKE_SYSTEM_EXPORT_INTERVAL_SECS",
            system_export_secs().to_string(),
        );
    phase_two_env(&mut cmd, &env)?;
    cmd.spawn().context("spawn lake-metastore")?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if std::net::TcpStream::connect(&addr).is_ok() {
            return Ok(format!("http://{addr}"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    bail!(
        "lake-metastore did not listen on {addr} within 60 s; log: {}",
        log.display()
    )
}
