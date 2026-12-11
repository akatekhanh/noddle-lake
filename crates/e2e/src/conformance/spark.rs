//! Spark with Iceberg's SparkCatalog (type `rest`) via `spark-submit`:
//! `clients/spark/conformance.py`. The Iceberg runtime and AWS bundle are
//! resolved by `--packages` into an Ivy cache under target/.
//!
//! Spark is found at `LAKE_E2E_SPARK_HOME`, `SPARK_HOME`, or the `pyspark`
//! package of a Python on PATH; Java at `JAVA_HOME`, `/usr/libexec/java_home`
//! or `java` on PATH (the macOS `/usr/bin/java` stub alone does not count).

use super::{ClientRun, SharedTable, cache_dir, script, skip};
use crate::harness::Stack;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const ICEBERG_VERSION: &str = "1.11.0";
/// Spark lines Iceberg 1.11.0 ships a runtime for (Scala 2.13 builds).
pub const SUPPORTED_SPARK: &[&str] = &["3.4", "3.5", "4.0", "4.1"];

pub struct Spark {
    home: PathBuf,
    python: String,
    java_home: Option<PathBuf>,
    /// `major.minor` of the Spark found.
    pub version: String,
    uri: String,
}

impl Spark {
    pub fn detect(stack: &Stack) -> Option<Self> {
        let found = java_home().and_then(|java| Ok((java, spark_home()?)));
        let (java_home, (home, python)) = match found {
            Ok(f) => f,
            Err(reason) => {
                skip("Spark", &reason);
                return None;
            }
        };
        let version = match spark_version(&home) {
            Some(v) if SUPPORTED_SPARK.contains(&v.as_str()) => v,
            other => {
                let reason = format!(
                    "Spark {} at {} has no Iceberg {ICEBERG_VERSION} runtime (runtimes exist for \
                     {SUPPORTED_SPARK:?}); point LAKE_E2E_SPARK_HOME at one, e.g. `pip install pyspark==4.1.4`",
                    other.unwrap_or_else(|| "?".into()),
                    home.display()
                );
                skip("Spark", &reason);
                return None;
            }
        };
        Some(Self {
            home,
            python,
            java_home,
            version,
            uri: stack.iceberg_endpoint(),
        })
    }

    fn packages(&self) -> String {
        format!(
            "org.apache.iceberg:iceberg-spark-runtime-{}_2.13:{ICEBERG_VERSION},\
             org.apache.iceberg:iceberg-aws-bundle:{ICEBERG_VERSION}",
            self.version
        )
    }

    /// The catalog `lake` as an external caller: bearer token, vended credentials, S3FileIO.
    fn catalog_conf(&self, token: &str, warehouse: &str) -> Vec<String> {
        let c = "spark.sql.catalog.lake";
        vec![
            format!("{c}=org.apache.iceberg.spark.SparkCatalog"),
            format!("{c}.type=rest"),
            format!("{c}.uri={}", self.uri),
            format!("{c}.warehouse={warehouse}"),
            format!("{c}.token={token}"),
            format!("{c}.header.X-Iceberg-Access-Delegation=vended-credentials"),
            format!("{c}.io-impl=org.apache.iceberg.aws.s3.S3FileIO"),
            "spark.sql.extensions=org.apache.iceberg.spark.extensions.IcebergSparkSessionExtensions"
                .into(),
            "spark.ui.enabled=false".into(),
            "spark.driver.host=127.0.0.1".into(),
        ]
    }

    /// `read` (list namespaces and tables, read all rows) or `append` `rows`.
    pub fn run(
        &self,
        action: &str,
        token: &str,
        table: &SharedTable,
        rows: Option<Value>,
    ) -> Result<ClientRun> {
        let args = json!({
            "namespace": table.schema,
            "table": table.table,
            "rows": rows.unwrap_or(Value::Null),
        });
        let ivy = cache_dir("ivy")?;
        let mut cmd = Command::new(self.home.join("bin").join("spark-submit"));
        cmd.args(["--master", "local[2]", "--packages", &self.packages()])
            .arg("--conf")
            .arg(format!("spark.jars.ivy={}", ivy.display()));
        for conf in self.catalog_conf(token, &table.catalog) {
            cmd.args(["--conf", &conf]);
        }
        cmd.arg(script("spark/conformance.py"))
            .arg(action)
            .arg(args.to_string())
            .env("SPARK_HOME", &self.home)
            .env("PYSPARK_PYTHON", &self.python)
            .env("PYSPARK_DRIVER_PYTHON", &self.python)
            .stdin(Stdio::null());
        if let Some(java) = &self.java_home {
            cmd.env("JAVA_HOME", java);
        }
        // Storage settings come from loadTable only, as for any external engine.
        for (key, _) in std::env::vars() {
            if key.starts_with("AWS_") {
                cmd.env_remove(key);
            }
        }
        let out = cmd.output().context("run spark-submit")?;
        Ok(ClientRun::from_output(&out))
    }
}

/// `Ok(Some(home))`, or `Ok(None)` when a working `java` is on PATH.
fn java_home() -> Result<Option<PathBuf>, String> {
    if let Some(home) = std::env::var_os("JAVA_HOME").map(PathBuf::from)
        && home.join("bin").join("java").is_file()
    {
        return Ok(Some(home));
    }
    let probe = Command::new("/usr/libexec/java_home")
        .stderr(Stdio::null())
        .output();
    if let Ok(out) = probe
        && out.status.success()
    {
        let home = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Ok(Some(PathBuf::from(home)));
    }
    if runs(Command::new("java").arg("-version")) {
        return Ok(None);
    }
    Err(
        "no Java runtime: set JAVA_HOME to a JDK 17+ (/usr/bin/java alone is the macOS stub)"
            .into(),
    )
}

/// (SPARK_HOME, python for PySpark).
fn spark_home() -> Result<(PathBuf, String), String> {
    let python = std::env::var("PYSPARK_PYTHON").unwrap_or_else(|_| "python3".into());
    for var in ["LAKE_E2E_SPARK_HOME", "SPARK_HOME"] {
        if let Some(home) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            let home = PathBuf::from(home);
            // A pip-installed pyspark: its own interpreter is two levels up the venv.
            let venv_python = venv_python(&home).unwrap_or(python);
            return Ok((home, venv_python));
        }
    }
    for py in python_candidates(&python) {
        if let Some(home) = pyspark_dir(&py) {
            return Ok((home, py));
        }
    }
    Err(
        "Spark is not installed: set LAKE_E2E_SPARK_HOME or SPARK_HOME, or pip install pyspark"
            .into(),
    )
}

/// `python`, the usual python3 names, and the same names next to the
/// `spark-submit` on PATH (a pip-installed pyspark's own interpreter).
fn python_candidates(python: &str) -> Vec<String> {
    let names = ["python3", "python3.13", "python3.12", "python3.11"];
    let mut all = vec![python.to_string()];
    all.extend(names.iter().map(|n| n.to_string()));
    if let Some(dir) = super::tool("spark-submit", "LAKE_E2E_SPARK_SUBMIT")
        .as_deref()
        .and_then(Path::parent)
    {
        all.extend(
            names
                .iter()
                .map(|n| dir.join(n).to_string_lossy().into_owned()),
        );
    }
    all
}

/// Where `py` has the pyspark package installed.
fn pyspark_dir(py: &str) -> Option<PathBuf> {
    let out = Command::new(py)
        .args([
            "-c",
            "import os, pyspark; print(os.path.dirname(pyspark.__file__))",
        ])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !dir.is_empty()).then(|| PathBuf::from(dir))
}

/// `<venv>/bin/python` for `<venv>/lib/pythonX.Y/site-packages/pyspark`.
fn venv_python(home: &Path) -> Option<String> {
    let venv = home.ancestors().nth(4)?;
    let python = venv.join("bin").join("python");
    python
        .is_file()
        .then(|| python.to_string_lossy().into_owned())
}

/// `major.minor` from `jars/spark-core_2.13-<version>.jar`.
fn spark_version(home: &Path) -> Option<String> {
    let jars = std::fs::read_dir(home.join("jars")).ok()?;
    let core = jars
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .find_map(|n| {
            n.strip_prefix("spark-core_2.13-")?
                .strip_suffix(".jar")
                .map(String::from)
        })?;
    let mut parts = core.split('.');
    Some(format!("{}.{}", parts.next()?, parts.next()?))
}

fn runs(cmd: &mut Command) -> bool {
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
