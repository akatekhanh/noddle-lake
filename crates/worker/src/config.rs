//! Typed worker configuration from argv + env. Fails fast with a usage line.

use crate::export::ExportSpec;
use std::path::PathBuf;
use std::time::Duration;

pub const USAGE: &str = "\
usage: lake-worker --endpoint <iceberg-rest-url> --catalog <name> --sql <statement> [--sql ...]
       lake-worker --endpoint <url> --catalog <name> --sql-stdin
                   (statements on stdin as a JSON array of strings; after any --sql)
       lake-worker --endpoint <url> --catalog <name> --export-table <schema.table>
                   --snapshot-id <id> --export-path <file.parquet>     (serve copy)
                   [--alias <name>] [--transaction] [--keep-external-access]
                   [--max-attempts <n>] [--backoff-ms <ms>] [--commit-barrier <path>]
                   [--extension-dir <path>] [--temp-dir <path>] [--storage-prefix <url-prefix>]
                   [--threads <n>] [--memory-limit <n>GB|<n>MB] [--label <text>]
env: LAKE_TOKEN (required; e.g. devjob:<name>), LAKE_WORKER_* mirror the flags";

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ConfigError {
    #[error("missing {0}\n{USAGE}")]
    Missing(&'static str),
    #[error("invalid value for {flag}: {value}\n{USAGE}")]
    Invalid { flag: String, value: String },
    #[error("--sql and --export-table are mutually exclusive\n{USAGE}")]
    SqlAndExport,
    #[error("unknown argument {0}\n{USAGE}")]
    Unknown(String),
    /// Never echoes the input: statements may carry row values.
    #[error("--sql-stdin: stdin is not a non-empty JSON array of strings")]
    Stdin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RetryConfig {
    /// Total attempts, first one included (1 = no retry).
    pub max_attempts: u32,
    pub base_backoff: Duration,
}

#[derive(Clone, PartialEq)]
pub struct Config {
    /// Iceberg REST base URL of the metastore (no trailing slash).
    pub endpoint: String,
    /// UC catalog name = Iceberg warehouse.
    pub catalog: String,
    /// DuckDB alias the catalog is attached as.
    pub alias: String,
    /// Bearer token for the metastore; never printed.
    pub token: String,
    pub statements: Vec<String>,
    /// More statements follow on stdin (`read_statements`); the caller
    /// appends them before running.
    pub sql_stdin: bool,
    /// Serve-copy mode: `statements` are this export's (see `export`).
    pub export: Option<ExportSpec>,
    /// Run all statements in one transaction (one Iceberg commit).
    pub transaction: bool,
    /// Skip `enable_external_access=false` after ATTACH (diagnostics only).
    pub keep_external_access: bool,
    pub retry: RetryConfig,
    /// Test hook: before COMMIT on the first attempt, announce readiness and
    /// wait until this path exists (lines up concurrent commits).
    pub commit_barrier: Option<PathBuf>,
    pub extension_dir: Option<PathBuf>,
    /// Storage URL prefix left reachable after enable_external_access=false
    /// (default `s3://`; vended credentials still scope what can be read).
    pub storage_prefix: String,
    /// DuckDB spill directory (default: <system temp>/lake-worker-<pid>).
    pub temp_dir: PathBuf,
    /// True when `temp_dir` is the per-process default, which the worker
    /// removes on exit; a directory the caller names is never removed.
    pub owns_temp_dir: bool,
    /// DuckDB `threads` (the job's compute size); None keeps DuckDB's default.
    pub threads: Option<u32>,
    /// DuckDB `memory_limit`, e.g. `16GB`; None keeps DuckDB's default.
    pub memory_limit: Option<String>,
    /// The process's tag (`workspace=<id> compute=<id>`); shown in `ps`
    /// and in this config's Debug output only.
    pub label: Option<String>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("endpoint", &self.endpoint)
            .field("catalog", &self.catalog)
            .field("alias", &self.alias)
            .field("token", &"<redacted>")
            .field("statements", &self.statements)
            .field("transaction", &self.transaction)
            .field("retry", &self.retry)
            .field("threads", &self.threads)
            .field("memory_limit", &self.memory_limit)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// Parses argv (without the program name); `env` looks up variables.
    pub fn parse<I, F>(args: I, env: F) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = String>,
        F: Fn(&str) -> Option<String>,
    {
        let mut raw = Raw::from_env(&env)?;
        let mut it = args.into_iter();
        while let Some(flag) = it.next() {
            raw.apply(&flag, &mut it)?;
        }
        let token = env("LAKE_TOKEN")
            .filter(|t| !t.is_empty())
            .ok_or(ConfigError::Missing("LAKE_TOKEN"))?;
        raw.finish(token)
    }
}

/// Settings as read so far: env first, then flags override.
struct Raw {
    endpoint: Option<String>,
    catalog: Option<String>,
    alias: String,
    statements: Vec<String>,
    sql_stdin: bool,
    transaction: bool,
    keep_external_access: bool,
    max_attempts: u64,
    backoff_ms: u64,
    commit_barrier: Option<PathBuf>,
    extension_dir: Option<PathBuf>,
    temp_dir: Option<PathBuf>,
    storage_prefix: String,
    export_table: Option<String>,
    snapshot_id: Option<i64>,
    export_path: Option<PathBuf>,
    threads: Option<String>,
    memory_limit: Option<String>,
    label: Option<String>,
}

impl Raw {
    fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let flag = |k: &str| env(k).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let path = |k: &str| env(k).map(PathBuf::from);
        Ok(Self {
            endpoint: env("LAKE_WORKER_ENDPOINT"),
            catalog: env("LAKE_WORKER_CATALOG"),
            alias: env("LAKE_WORKER_ALIAS").unwrap_or_else(|| "lake".into()),
            statements: vec![],
            sql_stdin: false,
            transaction: flag("LAKE_WORKER_TRANSACTION"),
            keep_external_access: flag("LAKE_WORKER_KEEP_EXTERNAL_ACCESS"),
            max_attempts: parse_num(
                "LAKE_WORKER_MAX_ATTEMPTS",
                env("LAKE_WORKER_MAX_ATTEMPTS"),
                1,
            )?,
            backoff_ms: parse_num("LAKE_WORKER_BACKOFF_MS", env("LAKE_WORKER_BACKOFF_MS"), 200)?,
            commit_barrier: path("LAKE_WORKER_COMMIT_BARRIER"),
            extension_dir: path("LAKE_WORKER_EXTENSION_DIR"),
            temp_dir: path("LAKE_WORKER_TEMP_DIR"),
            storage_prefix: env("LAKE_WORKER_STORAGE_PREFIX").unwrap_or_else(|| "s3://".into()),
            export_table: None,
            snapshot_id: None,
            export_path: None,
            threads: env("LAKE_WORKER_THREADS"),
            memory_limit: env("LAKE_WORKER_MEMORY_LIMIT"),
            label: env("LAKE_WORKER_LABEL"),
        })
    }

    /// Applies one flag, taking its value from `rest` when it has one.
    fn apply(
        &mut self,
        flag: &str,
        rest: &mut dyn Iterator<Item = String>,
    ) -> Result<(), ConfigError> {
        match flag {
            "--transaction" => self.transaction = true,
            "--sql-stdin" => self.sql_stdin = true,
            "--keep-external-access" => self.keep_external_access = true,
            _ => {
                let value = rest.next();
                self.apply_valued(flag, value)?;
            }
        }
        Ok(())
    }

    fn apply_valued(&mut self, flag: &str, value: Option<String>) -> Result<(), ConfigError> {
        let known = [
            "--endpoint",
            "--catalog",
            "--alias",
            "--sql",
            "--max-attempts",
            "--backoff-ms",
            "--commit-barrier",
            "--extension-dir",
            "--temp-dir",
            "--storage-prefix",
            "--export-table",
            "--snapshot-id",
            "--export-path",
            "--threads",
            "--memory-limit",
            "--label",
        ];
        let Some(name) = known.into_iter().find(|k| *k == flag) else {
            return Err(ConfigError::Unknown(flag.to_string()));
        };
        let value = value.ok_or(ConfigError::Missing(name))?;
        match name {
            "--endpoint" => self.endpoint = Some(value),
            "--catalog" => self.catalog = Some(value),
            "--alias" => self.alias = value,
            "--sql" => self.statements.push(value),
            "--max-attempts" => self.max_attempts = parse_num(name, Some(value), 1)?,
            "--backoff-ms" => self.backoff_ms = parse_num(name, Some(value), 200)?,
            "--commit-barrier" => self.commit_barrier = Some(PathBuf::from(value)),
            "--extension-dir" => self.extension_dir = Some(PathBuf::from(value)),
            "--temp-dir" => self.temp_dir = Some(PathBuf::from(value)),
            "--export-table" => self.export_table = Some(value),
            "--snapshot-id" => self.snapshot_id = Some(parse_snapshot(value)?),
            "--export-path" => self.export_path = Some(PathBuf::from(value)),
            "--threads" => self.threads = Some(value),
            "--memory-limit" => self.memory_limit = Some(value),
            "--label" => self.label = Some(value),
            _ => self.storage_prefix = value,
        }
        Ok(())
    }

    fn finish(self, token: String) -> Result<Config, ConfigError> {
        let endpoint = self
            .endpoint
            .clone()
            .ok_or(ConfigError::Missing("--endpoint"))?
            .trim_end_matches('/')
            .to_string();
        let catalog = self
            .catalog
            .clone()
            .ok_or(ConfigError::Missing("--catalog"))?;
        let export = self.export_spec(&catalog)?;
        let statements = match &export {
            Some(spec) if self.statements.is_empty() && !self.sql_stdin => {
                spec.statements(&self.alias)
            }
            Some(_) => return Err(ConfigError::SqlAndExport),
            None if self.statements.is_empty() && !self.sql_stdin => {
                return Err(ConfigError::Missing("--sql"));
            }
            None => self.statements,
        };
        let invalid = |flag: &str, value: String| ConfigError::Invalid {
            flag: flag.into(),
            value,
        };
        let max_attempts = u32::try_from(self.max_attempts)
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| invalid("--max-attempts", self.max_attempts.to_string()))?;
        if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
            return Err(invalid("--endpoint", endpoint));
        }
        let threads = parse_threads(self.threads.as_deref())?;
        let memory_limit = parse_memory(self.memory_limit.as_deref())?;
        Ok(Config {
            endpoint,
            catalog,
            alias: self.alias,
            token,
            statements,
            sql_stdin: self.sql_stdin,
            export,
            // A barrier only makes sense around a single commit.
            transaction: self.transaction || self.commit_barrier.is_some(),
            keep_external_access: self.keep_external_access,
            retry: RetryConfig {
                max_attempts,
                base_backoff: Duration::from_millis(self.backoff_ms),
            },
            commit_barrier: self.commit_barrier,
            extension_dir: self.extension_dir,
            storage_prefix: self.storage_prefix,
            owns_temp_dir: self.temp_dir.is_none(),
            temp_dir: self.temp_dir.unwrap_or_else(|| {
                std::env::temp_dir().join(format!("lake-worker-{}", std::process::id()))
            }),
            threads,
            memory_limit,
            label: self.label,
        })
    }
}

/// `--threads`: a positive count.
fn parse_threads(raw: Option<&str>) -> Result<Option<u32>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    raw.parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .map(Some)
        .ok_or_else(|| ConfigError::Invalid {
            flag: "--threads".into(),
            value: raw.into(),
        })
}

/// `--memory-limit`: digits then `GB` or `MB` (the only forms the agent
/// passes; anything else never reaches a SET statement).
fn parse_memory(raw: Option<&str>) -> Result<Option<String>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let digits = raw
        .strip_suffix("GB")
        .or_else(|| raw.strip_suffix("MB"))
        .unwrap_or("");
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.len() > 6 {
        return Err(ConfigError::Invalid {
            flag: "--memory-limit".into(),
            value: raw.into(),
        });
    }
    Ok(Some(raw.to_string()))
}

impl Raw {
    /// The export, when `--export-table` is given; it then needs the other two.
    fn export_spec(&self, catalog: &str) -> Result<Option<ExportSpec>, ConfigError> {
        let Some(name) = &self.export_table else {
            return Ok(None);
        };
        let (schema, table) =
            ExportSpec::parse_table(name, catalog).map_err(|_| ConfigError::Invalid {
                flag: "--export-table".into(),
                value: name.clone(),
            })?;
        Ok(Some(ExportSpec {
            schema,
            table,
            snapshot_id: self
                .snapshot_id
                .ok_or(ConfigError::Missing("--snapshot-id"))?,
            path: self
                .export_path
                .clone()
                .ok_or(ConfigError::Missing("--export-path"))?,
        }))
    }
}

/// The statements of `--sql-stdin`: a non-empty JSON array of strings.
pub fn read_statements(input: impl std::io::Read) -> Result<Vec<String>, ConfigError> {
    let statements: Vec<String> = serde_json::from_reader(input).map_err(|_| ConfigError::Stdin)?;
    if statements.is_empty() {
        return Err(ConfigError::Stdin);
    }
    Ok(statements)
}

fn parse_snapshot(value: String) -> Result<i64, ConfigError> {
    value.parse().map_err(|_| ConfigError::Invalid {
        flag: "--snapshot-id".into(),
        value,
    })
}

fn parse_num(flag: &str, value: Option<String>, default: u64) -> Result<u64, ConfigError> {
    match value {
        None => Ok(default),
        Some(v) => v.parse().map_err(|_| ConfigError::Invalid {
            flag: flag.into(),
            value: v,
        }),
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
