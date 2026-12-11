//! Locating and building the workspace binaries the tests spawn.

use super::env::repo_root;
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

/// `<target>/<profile>` of the running test binary.
pub(crate) fn target_dir() -> Result<PathBuf> {
    // Test binaries run from <target>/<profile>/deps/<bin>.
    let exe = std::env::current_exe().context("current exe")?;
    exe.parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .context("test binary is not under <target>/<profile>/deps")
}

/// How to build a binary the tests spawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Same profile as the tests.
    Test,
    /// Always release. The worker needs it: a debug build of bundled DuckDB
    /// defines DEBUG (D_ASSERT on) while the downloaded extensions are release
    /// builds, and the mix aborts on an allocator assertion in the
    /// commit-conflict path.
    Release,
}

/// A workspace binary, built on demand into this target dir
/// (`override_var` points at a prebuilt one instead).
pub fn binary(package: &str, bin: &str, override_var: &str, profile: Profile) -> Result<PathBuf> {
    if let Ok(p) = std::env::var(override_var) {
        return Ok(PathBuf::from(p));
    }
    // Build each binary once per test process.
    static BUILT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut built = BUILT.lock().unwrap_or_else(|e| e.into_inner());
    let profile_dir = target_dir()?;
    let root = profile_dir.parent().context("target root")?.to_path_buf();
    let (path, extra): (PathBuf, &[&str]) = match profile {
        Profile::Test => (profile_dir.join(bin), &[]),
        Profile::Release => (root.join("release").join(bin), &["--release"]),
    };
    if built.contains(&path) {
        return Ok(path);
    }
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["build", "-q", "-p", package, "--bin", bin])
        .args(extra)
        .env("CARGO_TARGET_DIR", &root)
        .current_dir(repo_root())
        .status()
        .context("cargo build")?;
    if !status.success() {
        bail!("cargo build -p {package} failed");
    }
    built.push(path.clone());
    Ok(path)
}
