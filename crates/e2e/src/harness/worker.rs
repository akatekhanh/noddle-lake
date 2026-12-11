//! `lake-worker` processes. AWS / S3 / LAKE_S3* / LAKE_STS* variables are
//! scrubbed, so the only storage settings a worker can use are the ones the
//! metastore returns from loadTable (R-02).

use super::build::{Profile, binary};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::process::{Child, Command, Output, Stdio};

pub struct Worker {
    cmd: Command,
}

impl Worker {
    pub fn new(endpoint: &str, catalog: &str, token: &str) -> Result<Self> {
        let mut cmd = Command::new(binary(
            "lake-worker",
            "lake-worker",
            "LAKE_WORKER_BIN",
            Profile::Release,
        )?);
        for (k, _) in std::env::vars() {
            if ["AWS_", "S3_", "LAKE_S3", "LAKE_STS", "LAKE_WORKER_"]
                .iter()
                .any(|p| k.starts_with(p))
            {
                cmd.env_remove(k);
            }
        }
        cmd.env("LAKE_TOKEN", token)
            .args(["--endpoint", endpoint, "--catalog", catalog])
            .stdin(Stdio::null());
        Ok(Self { cmd })
    }

    pub fn sql(mut self, sql: &str) -> Self {
        self.cmd.args(["--sql", sql]);
        self
    }

    pub fn args(mut self, args: &[&str]) -> Self {
        self.cmd.args(args);
        self
    }

    pub fn run(mut self) -> Result<WorkerOutput> {
        Ok(self.cmd.output().context("run lake-worker")?.into())
    }

    pub fn spawn(mut self) -> Result<Child> {
        Ok(self
            .cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?)
    }
}

/// Parsed JSON-lines output of one worker run.
#[derive(Debug)]
pub struct WorkerOutput {
    pub ok: bool,
    pub lines: Vec<Value>,
    pub stderr: String,
}

impl From<Output> for WorkerOutput {
    fn from(o: Output) -> Self {
        let lines = String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        Self {
            ok: o.status.success(),
            lines,
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }
}

impl WorkerOutput {
    /// Rows of statement `i` (0-based).
    pub fn rows(&self, i: usize) -> Vec<&Value> {
        self.lines
            .iter()
            .filter(|l| l["stmt"] == json!(i))
            .map(|l| &l["row"])
            .collect()
    }

    pub fn events(&self, name: &str) -> Vec<&Value> {
        self.lines
            .iter()
            .filter(|l| l["event"] == json!(name))
            .collect()
    }

    pub fn expect_ok(self) -> Self {
        assert!(
            self.ok,
            "lake-worker failed:\nstderr: {}\nstdout: {:?}",
            self.stderr, self.lines
        );
        self
    }
}
