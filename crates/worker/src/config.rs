//! Typed worker configuration from argv + env. Fails fast with a usage line.

use std::path::PathBuf;
use std::time::Duration;

pub const USAGE: &str = "\
usage: lake-worker --endpoint <iceberg-rest-url> --catalog <name> --sql <statement> [--sql ...]
                   [--alias <name>] [--transaction] [--keep-external-access]
                   [--max-attempts <n>] [--backoff-ms <ms>] [--commit-barrier <path>]
                   [--extension-dir <path>] [--temp-dir <path>] [--storage-prefix <url-prefix>]
env: LAKE_TOKEN (required; e.g. devjob:<name>), LAKE_WORKER_* mirror the flags";

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ConfigError {
    #[error("missing {0}\n{USAGE}")]
    Missing(&'static str),
    #[error("invalid value for {flag}: {value}\n{USAGE}")]
    Invalid { flag: String, value: String },
    #[error("unknown argument {0}\n{USAGE}")]
    Unknown(String),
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
        let env_flag = |k: &str| env(k).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let mut endpoint = env("LAKE_WORKER_ENDPOINT");
        let mut catalog = env("LAKE_WORKER_CATALOG");
        let mut alias = env("LAKE_WORKER_ALIAS").unwrap_or_else(|| "lake".into());
        let mut statements = vec![];
        let mut transaction = env_flag("LAKE_WORKER_TRANSACTION");
        let mut keep_external_access = env_flag("LAKE_WORKER_KEEP_EXTERNAL_ACCESS");
        let mut max_attempts = parse_num(
            "LAKE_WORKER_MAX_ATTEMPTS",
            env("LAKE_WORKER_MAX_ATTEMPTS"),
            1,
        )?;
        let mut backoff_ms =
            parse_num("LAKE_WORKER_BACKOFF_MS", env("LAKE_WORKER_BACKOFF_MS"), 200)?;
        let mut commit_barrier = env("LAKE_WORKER_COMMIT_BARRIER").map(PathBuf::from);
        let mut extension_dir = env("LAKE_WORKER_EXTENSION_DIR").map(PathBuf::from);
        let mut temp_dir = env("LAKE_WORKER_TEMP_DIR").map(PathBuf::from);
        let mut storage_prefix =
            env("LAKE_WORKER_STORAGE_PREFIX").unwrap_or_else(|| "s3://".into());

        let mut it = args.into_iter();
        while let Some(flag) = it.next() {
            let mut value = |name: &'static str| it.next().ok_or(ConfigError::Missing(name));
            match flag.as_str() {
                "--endpoint" => endpoint = Some(value("--endpoint value")?),
                "--catalog" => catalog = Some(value("--catalog value")?),
                "--alias" => alias = value("--alias value")?,
                "--sql" => statements.push(value("--sql value")?),
                "--transaction" => transaction = true,
                "--keep-external-access" => keep_external_access = true,
                "--max-attempts" => {
                    max_attempts =
                        parse_num("--max-attempts", Some(value("--max-attempts value")?), 1)?
                }
                "--backoff-ms" => {
                    backoff_ms = parse_num("--backoff-ms", Some(value("--backoff-ms value")?), 200)?
                }
                "--commit-barrier" => {
                    commit_barrier = Some(PathBuf::from(value("--commit-barrier value")?))
                }
                "--extension-dir" => {
                    extension_dir = Some(PathBuf::from(value("--extension-dir value")?))
                }
                "--temp-dir" => temp_dir = Some(PathBuf::from(value("--temp-dir value")?)),
                "--storage-prefix" => storage_prefix = value("--storage-prefix value")?,
                other => return Err(ConfigError::Unknown(other.to_string())),
            }
        }

        let endpoint = endpoint
            .ok_or(ConfigError::Missing("--endpoint"))?
            .trim_end_matches('/')
            .to_string();
        let catalog = catalog.ok_or(ConfigError::Missing("--catalog"))?;
        let token = env("LAKE_TOKEN")
            .filter(|t| !t.is_empty())
            .ok_or(ConfigError::Missing("LAKE_TOKEN"))?;
        if statements.is_empty() {
            return Err(ConfigError::Missing("--sql"));
        }
        if max_attempts == 0 {
            return Err(ConfigError::Invalid {
                flag: "--max-attempts".into(),
                value: "0".into(),
            });
        }
        if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
            return Err(ConfigError::Invalid {
                flag: "--endpoint".into(),
                value: endpoint,
            });
        }
        Ok(Self {
            endpoint,
            catalog,
            alias,
            token,
            statements,
            // A barrier only makes sense around a single commit.
            transaction: transaction || commit_barrier.is_some(),
            keep_external_access,
            retry: RetryConfig {
                max_attempts: max_attempts as u32,
                base_backoff: Duration::from_millis(backoff_ms),
            },
            commit_barrier,
            extension_dir,
            storage_prefix,
            owns_temp_dir: temp_dir.is_none(),
            temp_dir: temp_dir.unwrap_or_else(|| {
                std::env::temp_dir().join(format!("lake-worker-{}", std::process::id()))
            }),
        })
    }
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
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn with_token(k: &str) -> Option<String> {
        (k == "LAKE_TOKEN").then(|| "devjob:alice".to_string())
    }

    #[test]
    fn parses_flags_and_token_from_env() {
        let c = Config::parse(
            args(&[
                "--endpoint",
                "http://h/iceberg/",
                "--catalog",
                "c",
                "--sql",
                "SELECT 1",
                "--max-attempts",
                "3",
            ]),
            with_token,
        )
        .unwrap();
        assert_eq!(c.endpoint, "http://h/iceberg");
        assert_eq!(c.token, "devjob:alice");
        assert_eq!(c.alias, "lake");
        assert_eq!(c.retry.max_attempts, 3);
        assert_eq!(c.storage_prefix, "s3://");
        assert!(c.owns_temp_dir);
        assert!(!c.transaction);
        assert!(
            !format!("{c:?}").contains("alice"),
            "token leaks through Debug"
        );
    }

    #[test]
    fn fails_fast() {
        assert_eq!(
            Config::parse(args(&["--catalog", "c", "--sql", "x"]), with_token),
            Err(ConfigError::Missing("--endpoint"))
        );
        assert_eq!(
            Config::parse(
                args(&["--endpoint", "http://h", "--catalog", "c", "--sql", "x"]),
                |_| None
            ),
            Err(ConfigError::Missing("LAKE_TOKEN"))
        );
        assert_eq!(
            Config::parse(
                args(&["--endpoint", "http://h", "--catalog", "c"]),
                with_token
            ),
            Err(ConfigError::Missing("--sql"))
        );
        assert!(matches!(
            Config::parse(args(&["--bogus"]), with_token),
            Err(ConfigError::Unknown(_))
        ));
        assert!(matches!(
            Config::parse(
                args(&["--endpoint", "h", "--catalog", "c", "--sql", "x"]),
                with_token
            ),
            Err(ConfigError::Invalid { .. })
        ));
    }

    #[test]
    fn barrier_implies_transaction() {
        let c = Config::parse(
            args(&[
                "--endpoint",
                "http://h",
                "--catalog",
                "c",
                "--sql",
                "x",
                "--commit-barrier",
                "/tmp/go",
            ]),
            with_token,
        )
        .unwrap();
        assert!(c.transaction);
    }
}
