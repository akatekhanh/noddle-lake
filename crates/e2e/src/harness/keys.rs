//! Settings the phase-2 processes share: token keys, the dev PKI and the
//! data plane's serving-secret directory. One value per test process.

use super::build::{Profile, binary, target_dir};
use super::env::{Env, repo_root};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// LAKE_TOKEN_KEY and LAKE_DATA_TOKEN_KEY: from env / .env, else random for
/// this test process (the metastore and the gateway both get them).
pub struct Keys {
    pub token_key: String,
    pub data_token_key: String,
}

pub fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let env = Env::load();
        let random = || uuid::Uuid::new_v4().simple().to_string();
        Keys {
            token_key: env.opt("LAKE_TOKEN_KEY").unwrap_or_else(random),
            data_token_key: env.opt("LAKE_DATA_TOKEN_KEY").unwrap_or_else(random),
        }
    })
}

/// The dev PKI (dev/pki.sh), created when missing.
pub struct Pki {
    pub dir: PathBuf,
}

impl Pki {
    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

pub fn pki() -> Result<Pki> {
    static READY: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let dir = READY
        .get_or_init(|| ensure_pki().map_err(|e| format!("{e:#}")))
        .clone()
        .map_err(anyhow::Error::msg)?;
    Ok(Pki { dir })
}

fn ensure_pki() -> Result<PathBuf> {
    let bin = binary(
        "lake-e2e",
        "lake-dev-pki",
        "LAKE_DEV_PKI_BIN",
        Profile::Test,
    )?;
    let status = Command::new(bin)
        .current_dir(repo_root())
        .stdout(std::process::Stdio::null())
        .status()
        .context("run lake-dev-pki")?;
    if !status.success() {
        bail!("lake-dev-pki failed");
    }
    Ok(repo_root().join("dev/pki"))
}

/// Read-only serving users' passwords: written by agents, read by the gateway.
///
/// The e2e metastore has its own database, so workspaces it creates get new
/// ids and ClickHouse databases of their own. The default workspace does
/// not: its id is the fixed dev tenant's, so `ws_<default>` and its reader
/// user are the same in ClickHouse for the dev stack and the e2e harness.
/// Use the dev stack's directory when it is configured; two directories
/// would make each side reset the other's password for that reader.
pub fn serving_secret_dir() -> Result<PathBuf> {
    match Env::load().opt("LAKE_SERVING_SECRET_DIR") {
        Some(dir) => Ok(absolute(PathBuf::from(dir))),
        None => Ok(target_dir()?.join("e2e-serving-secrets")),
    }
}

fn absolute(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        repo_root().join(path)
    }
}

/// A short id of this test process, shared by every name it makes for
/// things that outlive it (agent identities, accounts).
pub fn run_id() -> &'static str {
    static RUN: OnceLock<String> = OnceLock::new();
    RUN.get_or_init(|| uuid::Uuid::new_v4().simple().to_string()[..8].to_string())
}

/// An agent identity of this run for `role`: `agent-e2e-<run>-<role>`.
/// Identities are platform-unique and a revoked one is never accepted
/// again (business-spec tenancy.data_planes), so each run makes new ones.
pub fn run_agent(role: &str) -> String {
    format!("agent-e2e-{}-{role}", run_id())
}

/// Directory with a client certificate for `name` (CN = `name`), signed by
/// the dev CA: dev/pki for the set's own agents (agent-1, agent-2), else a
/// per-run directory under the target dir, so no run adds files to dev/pki.
pub fn agent_cert_dir(name: &str) -> Result<PathBuf> {
    let dev = pki()?.dir;
    if dev.join(format!("{name}.pem")).exists() && !name.starts_with("agent-e2e-") {
        return Ok(dev);
    }
    let dir = target_dir()?.join("e2e-pki");
    if !dir.join(format!("{name}.pem")).exists() {
        crate::pki::issue_agent(&dev, &dir, name)?;
    }
    Ok(dir)
}
