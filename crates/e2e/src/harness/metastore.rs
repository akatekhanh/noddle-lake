//! The metastore under test: reused via `LAKE_E2E_METASTORE_URL`, otherwise
//! one `lake-metastore` per test binary on `LAKE_E2E_PORT` (default 8481),
//! killed by a shell watchdog when the test process exits.

use super::build::{Profile, binary, target_dir};
use super::env::Env;
use super::keys;
use anyhow::{Context, Result, bail};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Env the metastore reads (shared interface); passed through from .env.
const PASS_THROUGH: &[&str] = &[
    "LAKE_DATABASE_URL",
    "LAKE_OPENFGA_URL",
    "LAKE_S3_ENDPOINT",
    "LAKE_S3_REGION",
    "LAKE_S3_BUCKET",
    "LAKE_S3_ACCESS_KEY",
    "LAKE_S3_SECRET_KEY",
    "LAKE_STS_ENDPOINT",
    "LAKE_STS_ACCESS_KEY",
    "LAKE_STS_SECRET_KEY",
    "LAKE_STS_ROLE_ARN",
    "LAKE_METASTORE_ADMINS",
    "LAKE_ACCOUNT_ADMINS",
    "RUST_LOG",
];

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
        );
    Ok(())
}

/// Base URL of the metastore (started once per test binary).
pub fn url() -> Result<String> {
    static URL: OnceLock<Result<String, String>> = OnceLock::new();
    URL.get_or_init(|| start().map_err(|e| format!("{e:#}")))
        .clone()
        .map_err(anyhow::Error::msg)
}

fn start() -> Result<String> {
    let env = Env::load();
    if let Some(url) = env.opt("LAKE_E2E_METASTORE_URL") {
        return Ok(url.trim_end_matches('/').to_string());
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
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(r#""$0" > "$1" 2>&1 & child=$!; trap 'kill $child 2>/dev/null' EXIT; while kill -0 "$2" 2>/dev/null && kill -0 $child 2>/dev/null; do sleep 0.3; done"#)
        .arg(&bin)
        .arg(&log)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null());
    for key in PASS_THROUGH {
        if let Some(v) = env.opt(key) {
            cmd.env(key, v);
        }
    }
    cmd.env("LAKE_DEV_AUTH", "1").env("LAKE_LISTEN", &addr);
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
