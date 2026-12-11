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
pub fn serving_secret_dir() -> Result<PathBuf> {
    Ok(target_dir()?.join("e2e-serving-secrets"))
}
