//! PyIceberg through `uv run` with pinned versions (no project, no venv to
//! keep): `clients/pyiceberg/conformance.py`.

use super::{ClientRun, SharedTable, cache_dir, script, skip, tool};
use crate::harness::Stack;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const PYICEBERG: &str = "pyiceberg[pyarrow]==0.12.0";
pub const PYARROW: &str = "pyarrow==26.0.1";

pub struct PyIceberg {
    uv: PathBuf,
    uri: String,
}

impl PyIceberg {
    /// Needs `uv` on PATH (or `LAKE_E2E_UV`).
    pub fn detect(stack: &Stack) -> Option<Self> {
        let Some(uv) = tool("uv", "LAKE_E2E_UV") else {
            skip(
                "PyIceberg",
                "uv is not installed (https://docs.astral.sh/uv/)",
            );
            return None;
        };
        Some(Self {
            uv,
            uri: stack.iceberg_endpoint(),
        })
    }

    /// `read` (list namespaces and tables, read all rows) or `append` `rows`,
    /// as the bearer `token`.
    pub fn run(
        &self,
        action: &str,
        token: &str,
        table: &SharedTable,
        rows: Option<Value>,
    ) -> Result<ClientRun> {
        let args = json!({
            "uri": self.uri,
            "warehouse": table.catalog,
            "token": token,
            "namespace": table.schema,
            "table": table.table,
            "rows": rows.unwrap_or(Value::Null),
        });
        let mut cmd = Command::new(&self.uv);
        cmd.args(["run", "--no-project", "--quiet", "--with", PYICEBERG])
            .args(["--with", PYARROW, "python"])
            .arg(script("pyiceberg/conformance.py"))
            .arg(action)
            .arg(args.to_string())
            .env("UV_CACHE_DIR", cache_dir("uv-cache")?)
            .stdin(Stdio::null());
        // Storage settings come from loadTable only, as for any external engine.
        for (key, _) in std::env::vars() {
            if key.starts_with("AWS_") || key.starts_with("PYICEBERG_") {
                cmd.env_remove(key);
            }
        }
        let out = cmd.output().context("run uv")?;
        Ok(ClientRun::from_output(&out))
    }
}
