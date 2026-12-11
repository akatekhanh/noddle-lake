//! Real-client conformance suite (contracts/architecture.yaml P-UC-01):
//! PyIceberg, Spark and ClickHouse talk to the metastore's Iceberg REST
//! catalog as external callers (`Bearer dev:<name>`), on a table DuckDB wrote.
//!
//! - `pyiceberg`, `spark`, `clickhouse`: one runner per client. A runner's
//!   `detect` returns None, after printing why, when the client's tools are
//!   not installed; the test then returns early (skips) instead of failing.
//! - Client scripts live in `crates/e2e/clients/`; downloads (Python wheels,
//!   Maven jars) are cached under `<repo>/target/conformance/`.

pub mod clickhouse;
pub mod pyiceberg;
pub mod spark;

use crate::harness::env::repo_root;
use crate::harness::{Stack, unique};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

/// The rows DuckDB writes before any client runs.
pub fn duckdb_rows() -> Value {
    json!([{"id": 1, "v": "a"}, {"id": 2, "v": "b"}, {"id": 3, "v": "c"}])
}

/// A table written by DuckDB that an external caller tries to use.
pub struct SharedTable {
    pub user: String,
    pub catalog: String,
    pub schema: String,
    pub table: String,
}

impl SharedTable {
    /// `catalog.schema.table`, as the lake API names it.
    pub fn full_name(&self) -> String {
        format!("{}.{}.{}", self.catalog, self.schema, self.table)
    }

    /// The table inside a `lake-worker` session (catalog attached as `lake`).
    fn worker_name(&self) -> String {
        format!("lake.{}.{}", self.schema, self.table)
    }

    /// The bearer value of the external caller.
    pub fn external_token(&self) -> String {
        format!("dev:{}", self.user)
    }

    /// A fresh sandbox where `user` owns a DuckDB-written table of
    /// `duckdb_rows()`; with `external_use`, the user also holds EXTERNAL USE
    /// SCHEMA on the catalog (granted by its owner, the admin).
    pub async fn create(stack: &Stack, user: &str, external_use: bool) -> Result<Self> {
        let extra: &[&str] = if external_use {
            &["EXTERNAL USE SCHEMA"]
        } else {
            &[]
        };
        let sb = stack.sandbox(user, extra).await?;
        let shared = Self {
            user: user.to_string(),
            catalog: sb.catalog,
            schema: sb.schema,
            table: unique("t"),
        };
        let name = shared.worker_name();
        stack
            .worker(&shared.catalog, user)?
            .sql(&format!("CREATE TABLE {name} (id INTEGER, v VARCHAR)"))
            .sql(&format!(
                "INSERT INTO {name} VALUES (1, 'a'), (2, 'b'), (3, 'c')"
            ))
            .run()?
            .expect_ok();
        Ok(shared)
    }

    /// A row filter set by the table's owner (AC-CRED-02 input).
    pub async fn add_row_filter(&self, stack: &Stack) -> Result<()> {
        stack
            .user(&self.user)
            .set_row_filter(&self.full_name(), "id > 1")
            .await?;
        Ok(())
    }

    /// Every row, read back by DuckDB (the platform job of the owner).
    pub fn rows_by_duckdb(&self, stack: &Stack) -> Result<Value> {
        let out = stack
            .worker(&self.catalog, &self.user)?
            .sql(&format!(
                "SELECT id, v FROM {} ORDER BY id",
                self.worker_name()
            ))
            .run()?
            .expect_ok();
        Ok(Value::Array(out.rows(0).into_iter().cloned().collect()))
    }
}

/// What one client process reported.
#[derive(Debug)]
pub struct ClientRun {
    pub ok: bool,
    /// The JSON after `RESULT ` in stdout (Null when the client printed none).
    pub result: Value,
    /// stdout + stderr, for assertion messages.
    pub log: String,
}

impl ClientRun {
    pub fn from_output(o: &Output) -> Self {
        let stdout = String::from_utf8_lossy(&o.stdout);
        let result = stdout
            .lines()
            .filter_map(|l| l.strip_prefix("RESULT "))
            .filter_map(|l| serde_json::from_str(l).ok())
            .next_back()
            .unwrap_or(Value::Null);
        Self {
            ok: o.status.success() && result.get("error").is_none(),
            result,
            log: format!("{stdout}\n{}", String::from_utf8_lossy(&o.stderr)),
        }
    }

    /// The result of a run that must succeed.
    pub fn expect_ok(self) -> Value {
        assert!(
            self.ok,
            "client run failed: {}\n{}",
            self.result,
            tail(&self.log)
        );
        self.result
    }

    /// A run that must fail with an error mentioning `needle`.
    pub fn expect_denied(self, needle: &str) {
        assert!(!self.ok, "client run should be denied: {}", self.result);
        let message = self.result["message"].as_str().unwrap_or_default();
        assert!(
            message.contains(needle),
            "error lacks {needle:?}: {}\n{}",
            self.result,
            tail(&self.log)
        );
    }
}

/// The last lines of a long client log.
fn tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

/// Prints why a conformance test skips; the test then returns.
pub fn skip(client: &str, reason: &str) {
    eprintln!("SKIP {client} conformance: {reason}");
}

/// `name` on PATH (or `override_var`, when set).
pub fn tool(name: &str, override_var: &str) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(override_var).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// Download cache of one client: `<repo>/target/conformance/<name>`
/// (`LAKE_E2E_CLIENT_CACHE` replaces `<repo>/target/conformance`).
pub fn cache_dir(name: &str) -> Result<PathBuf> {
    let root = std::env::var_os("LAKE_E2E_CLIENT_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join("target").join("conformance"));
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    Ok(dir)
}

/// A client script under `crates/e2e/clients/`.
pub fn script(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("clients")
        .join(relative)
}

/// Single quotes doubled, for SQL string literals.
pub fn sql_string(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}
