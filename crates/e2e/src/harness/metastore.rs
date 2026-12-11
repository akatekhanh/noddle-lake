//! The metastore under test: reused via `LAKE_E2E_METASTORE_URL`, otherwise
//! one `lake-metastore` per test binary on `LAKE_E2E_PORT` (default 8481),
//! killed by a shell watchdog when the test process exits.

use super::build::{Profile, binary, target_dir};
use super::env::Env;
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
    "RUST_LOG",
];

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
    let log = target_dir().join("lake-metastore-e2e.log");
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
