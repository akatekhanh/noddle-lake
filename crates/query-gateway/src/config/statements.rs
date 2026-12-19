//! Configuration of warehouse statements and database credentials.

use super::ConfigError;
use lake_oltp::adapters::ServerConfig;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct StatementConfig {
    /// Iceberg REST base the warehouse attaches catalogs from
    /// (`LAKE_GATEWAY_CATALOG_URL`; default the metastore's; a hybrid data
    /// plane points it at the agent's catalog proxy).
    pub catalog_url: String,
    /// Storage reachable once DuckDB's external access is off
    /// (`LAKE_GATEWAY_STORAGE_PREFIX`, default `s3://`).
    pub storage_prefix: String,
    /// Pre-staged DuckDB extensions (`LAKE_GATEWAY_EXTENSION_DIR`, else
    /// `LAKE_WORKER_EXTENSION_DIR`).
    pub extension_dir: Option<String>,
    /// Spill directories (`LAKE_GATEWAY_SCRATCH_DIR`).
    pub scratch_dir: PathBuf,
    /// The data plane's statement log, M2 (`LAKE_GATEWAY_HISTORY_DIR`).
    pub history_dir: PathBuf,
    /// How long finished statements stay in memory
    /// (`LAKE_GATEWAY_STATEMENT_TTL_SECS`, default 3600).
    pub ttl: Duration,
    /// Operational Postgres (`LAKE_OLTP_URL` or `LAKE_OLTP_*`, as the agent);
    /// unset, the gateway issues no database credentials.
    pub oltp: Option<ServerConfig>,
    /// Host and port apps reach it at (`LAKE_GATEWAY_OLTP_HOST`, `_PORT`),
    /// when not the admin login's.
    pub oltp_host: Option<String>,
    pub oltp_port: Option<u16>,
    /// The data plane's AI gateway the AI functions call (phase 14,
    /// `LAKE_GATEWAY_AI_URL`, else `LAKE_AI_GATEWAY_URL`, else the local one
    /// on 8487; `off` disables).
    pub ai_url: Option<String>,
    /// Rows one statement may send to AI functions
    /// (`LAKE_GATEWAY_AI_MAX_ROWS`, default 1000) and calls in flight
    /// (`LAKE_GATEWAY_AI_CONCURRENCY`, default 8).
    pub ai_limits: lake_worker::ai_sql::AiLimits,
}

impl StatementConfig {
    pub fn from_env(
        env: &dyn Fn(&str) -> Option<String>,
        metastore_url: &str,
    ) -> Result<Self, ConfigError> {
        let get = |key: &str| env(key).filter(|v| !v.is_empty());
        let or = |key: &str, default: String| get(key).unwrap_or(default);
        let default_catalog = format!(
            "{}/api/2.1/unity-catalog/iceberg",
            metastore_url.trim_end_matches('/')
        );
        let ttl = match get("LAKE_GATEWAY_STATEMENT_TTL_SECS") {
            Some(v) => v
                .parse::<u64>()
                .ok()
                .filter(|s| *s > 0)
                .ok_or(ConfigError::Invalid("LAKE_GATEWAY_STATEMENT_TTL_SECS"))?,
            None => 3600,
        };
        let oltp_port = get("LAKE_GATEWAY_OLTP_PORT")
            .map(|v| {
                v.parse()
                    .map_err(|_| ConfigError::Invalid("LAKE_GATEWAY_OLTP_PORT"))
            })
            .transpose()?;
        let oltp = ServerConfig::from_env(env).map_err(|e| ConfigError::Invalid(e.key))?;
        let positive = |key: &'static str, default: u64| -> Result<u64, ConfigError> {
            match get(key) {
                None => Ok(default),
                Some(v) => v
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or(ConfigError::Invalid(key)),
            }
        };
        let warehouse = lake_worker::ai_sql::AiLimits::WAREHOUSE;
        let ai_limits = lake_worker::ai_sql::AiLimits {
            max_rows: positive("LAKE_GATEWAY_AI_MAX_ROWS", warehouse.max_rows)?,
            concurrency: usize::try_from(
                positive("LAKE_GATEWAY_AI_CONCURRENCY", warehouse.concurrency as u64)?.min(64),
            )
            .unwrap_or(warehouse.concurrency),
        };
        let ai_url = match get("LAKE_GATEWAY_AI_URL").or_else(|| get("LAKE_AI_GATEWAY_URL")) {
            Some(v) if v.trim().eq_ignore_ascii_case("off") => None,
            Some(v) => Some(v),
            None => Some("http://127.0.0.1:8487".to_string()),
        };
        Ok(Self {
            catalog_url: or("LAKE_GATEWAY_CATALOG_URL", default_catalog),
            storage_prefix: or("LAKE_GATEWAY_STORAGE_PREFIX", "s3://".into()),
            extension_dir: get("LAKE_GATEWAY_EXTENSION_DIR")
                .or_else(|| get("LAKE_WORKER_EXTENSION_DIR")),
            scratch_dir: or("LAKE_GATEWAY_SCRATCH_DIR", ".local/gateway/scratch".into()).into(),
            history_dir: or("LAKE_GATEWAY_HISTORY_DIR", ".local/gateway/history".into()).into(),
            ttl: Duration::from_secs(ttl),
            oltp,
            oltp_host: get("LAKE_GATEWAY_OLTP_HOST"),
            oltp_port,
            ai_url,
            ai_limits,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_the_metastore() {
        let c = StatementConfig::from_env(&|_| None, "http://m:1/").unwrap();
        assert_eq!(c.catalog_url, "http://m:1/api/2.1/unity-catalog/iceberg");
        assert_eq!(c.ttl, Duration::from_secs(3600));
        assert!(c.oltp.is_none());
        let bad = |k: &str| (k == "LAKE_GATEWAY_STATEMENT_TTL_SECS").then(|| "0".to_string());
        assert_eq!(
            StatementConfig::from_env(&bad, "http://m"),
            Err(ConfigError::Invalid("LAKE_GATEWAY_STATEMENT_TTL_SECS"))
        );
    }

    #[test]
    fn ai_settings_default_to_the_local_gateway_and_warehouse_limits() {
        let c = StatementConfig::from_env(&|_| None, "http://m").unwrap();
        assert_eq!(c.ai_url.as_deref(), Some("http://127.0.0.1:8487"));
        assert_eq!(c.ai_limits, lake_worker::ai_sql::AiLimits::WAREHOUSE);
        let env = |k: &str| match k {
            "LAKE_GATEWAY_AI_URL" => Some("off".to_string()),
            "LAKE_GATEWAY_AI_MAX_ROWS" => Some("50".to_string()),
            _ => None,
        };
        let c = StatementConfig::from_env(&env, "http://m").unwrap();
        assert_eq!((c.ai_url, c.ai_limits.max_rows), (None, 50));
        let bad = |k: &str| (k == "LAKE_GATEWAY_AI_MAX_ROWS").then(|| "0".to_string());
        assert_eq!(
            StatementConfig::from_env(&bad, "http://m"),
            Err(ConfigError::Invalid("LAKE_GATEWAY_AI_MAX_ROWS"))
        );
    }
}
