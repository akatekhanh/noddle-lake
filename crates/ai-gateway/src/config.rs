//! Typed AI gateway configuration from the environment. Fails fast at
//! startup. Shared names (`LAKE_DATA_TOKEN_KEY`, `LAKE_OPENFGA_*`,
//! `LAKE_METASTORE_URL`, `LAKE_GATEWAY_ACCOUNT_ID`, `LAKE_SECRET_STORE_*`)
//! mean what they mean to the query gateway; the rest are
//! `LAKE_AI_GATEWAY_*`.

use std::path::PathBuf;

use lake_query_gateway::adapters::cors::{CorsPolicy, OriginError};
use lake_query_gateway::domain::token::MIN_KEY_BYTES;
use uuid::Uuid;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("{0} must be at least {1} bytes")]
    ShortKey(&'static str, usize),
    #[error("{0} must be a UUID")]
    NotUuid(&'static str),
    #[error(transparent)]
    Origins(#[from] OriginError),
}

#[derive(Clone, PartialEq)]
pub struct AiGatewayConfig {
    /// `LAKE_AI_GATEWAY_LISTEN`, default 127.0.0.1:8487.
    pub listen: String,
    /// HMAC key of data tokens and of the service token; never printed.
    pub data_token_key: Vec<u8>,
    pub openfga_url: String,
    /// The bootstrap account's store name (as the query gateway).
    pub openfga_store: Option<String>,
    /// The only account served, when pinned.
    pub account_id: Option<Uuid>,
    pub metastore_url: String,
    /// The data plane's secret store, shared with the query gateway
    /// (`LAKE_SECRET_STORE_DIR`): provider keys are the `api_key` option of
    /// each connection.
    pub secret_dir: PathBuf,
    /// The store's key file (`LAKE_SECRET_STORE_KEY_FILE`); unset, this
    /// data plane holds no provider key.
    pub secret_key_file: Option<PathBuf>,
    /// Payload log (`LAKE_AI_GATEWAY_PAYLOAD_DIR`).
    pub payload_dir: PathBuf,
    /// Q&A space conversations, kept in the data plane
    /// (`LAKE_AI_GATEWAY_STATE_DIR`; phase 16).
    pub state_dir: PathBuf,
    /// Iceberg REST base index tables are read from
    /// (`LAKE_AI_GATEWAY_CATALOG_URL`, default the metastore's).
    pub catalog_url: String,
    /// The catalog API the SQL assistant reads metadata from with a catalog
    /// token for the caller (`LAKE_AI_GATEWAY_UC_URL`, default the
    /// metastore's `/api/2.1/unity-catalog`; phase 15).
    pub uc_url: String,
    /// `LAKE_AI_GATEWAY_STORAGE_PREFIX`, default `s3://`.
    pub storage_prefix: String,
    /// `LAKE_AI_GATEWAY_EXTENSION_DIR`, else `LAKE_WORKER_EXTENSION_DIR`.
    pub extension_dir: Option<String>,
    /// `LAKE_AI_GATEWAY_SCRATCH_DIR`.
    pub scratch_dir: PathBuf,
    /// `LAKE_AI_GATEWAY_ALLOWED_ORIGINS`, comma-separated.
    pub cors: CorsPolicy,
}

impl std::fmt::Debug for AiGatewayConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiGatewayConfig")
            .field("listen", &self.listen)
            .field("openfga_url", &self.openfga_url)
            .field("account_id", &self.account_id)
            .field("metastore_url", &self.metastore_url)
            .field("catalog_url", &self.catalog_url)
            .field("uc_url", &self.uc_url)
            .field("secret_dir", &self.secret_dir)
            .field("secret_key_file", &self.secret_key_file.is_some())
            .finish_non_exhaustive()
    }
}

impl AiGatewayConfig {
    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |key: &'static str| env(key).filter(|v| !v.is_empty());
        let or = |key: &'static str, default: &str| get(key).unwrap_or_else(|| default.into());
        let metastore_url = or("LAKE_METASTORE_URL", "http://127.0.0.1:8480");
        let default_catalog = format!(
            "{}/api/2.1/unity-catalog/iceberg",
            metastore_url.trim_end_matches('/')
        );
        let default_uc = format!(
            "{}/api/2.1/unity-catalog",
            metastore_url.trim_end_matches('/')
        );
        Ok(Self {
            listen: or("LAKE_AI_GATEWAY_LISTEN", "127.0.0.1:8487"),
            data_token_key: data_token_key(get("LAKE_DATA_TOKEN_KEY"))?,
            openfga_url: get("LAKE_OPENFGA_URL").ok_or(ConfigError::Missing("LAKE_OPENFGA_URL"))?,
            openfga_store: get("LAKE_OPENFGA_STORE"),
            account_id: account_id(get("LAKE_GATEWAY_ACCOUNT_ID"))?,
            secret_dir: or("LAKE_SECRET_STORE_DIR", ".local/run/secrets").into(),
            secret_key_file: get("LAKE_SECRET_STORE_KEY_FILE").map(PathBuf::from),
            payload_dir: or("LAKE_AI_GATEWAY_PAYLOAD_DIR", ".local/run/ai-payloads").into(),
            state_dir: or("LAKE_AI_GATEWAY_STATE_DIR", ".local/run/ai-state").into(),
            catalog_url: get("LAKE_AI_GATEWAY_CATALOG_URL").unwrap_or(default_catalog),
            uc_url: get("LAKE_AI_GATEWAY_UC_URL").unwrap_or(default_uc),
            storage_prefix: or("LAKE_AI_GATEWAY_STORAGE_PREFIX", "s3://"),
            extension_dir: get("LAKE_AI_GATEWAY_EXTENSION_DIR")
                .or_else(|| get("LAKE_WORKER_EXTENSION_DIR")),
            scratch_dir: or("LAKE_AI_GATEWAY_SCRATCH_DIR", ".local/run/ai-scratch").into(),
            cors: CorsPolicy::parse(&or("LAKE_AI_GATEWAY_ALLOWED_ORIGINS", ""))?,
            metastore_url,
        })
    }
}

fn account_id(value: Option<String>) -> Result<Option<Uuid>, ConfigError> {
    value
        .map(|v| {
            Uuid::parse_str(v.trim()).map_err(|_| ConfigError::NotUuid("LAKE_GATEWAY_ACCOUNT_ID"))
        })
        .transpose()
}

fn data_token_key(value: Option<String>) -> Result<Vec<u8>, ConfigError> {
    const NAME: &str = "LAKE_DATA_TOKEN_KEY";
    let key = value.ok_or(ConfigError::Missing(NAME))?.into_bytes();
    if key.len() < MIN_KEY_BYTES {
        return Err(ConfigError::ShortKey(NAME, MIN_KEY_BYTES));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_a_hidden_key() {
        let env = |k: &str| match k {
            "LAKE_DATA_TOKEN_KEY" => Some("very-secret-very-secret-very-secret".to_string()),
            "LAKE_OPENFGA_URL" => Some("http://fga".to_string()),
            _ => None,
        };
        let c = AiGatewayConfig::from_env(&env).unwrap();
        assert_eq!(c.listen, "127.0.0.1:8487");
        assert_eq!(c.secret_dir, PathBuf::from(".local/run/secrets"));
        assert_eq!(c.secret_key_file, None, "no provider keys by default");
        assert_eq!(
            c.catalog_url,
            "http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg"
        );
        assert_eq!(c.uc_url, "http://127.0.0.1:8480/api/2.1/unity-catalog");
        assert!(!format!("{c:?}").contains("very-secret"));
        assert_eq!(
            AiGatewayConfig::from_env(&|_| None),
            Err(ConfigError::Missing("LAKE_DATA_TOKEN_KEY"))
        );
        let short = |k: &str| (k == "LAKE_DATA_TOKEN_KEY").then(|| "x".to_string());
        assert_eq!(
            AiGatewayConfig::from_env(&short),
            Err(ConfigError::ShortKey("LAKE_DATA_TOKEN_KEY", 32))
        );
    }

    #[test]
    fn the_origin_allowlist_takes_a_workspace_host_pattern() {
        let with = |origins: &'static str| {
            move |k: &str| match k {
                "LAKE_DATA_TOKEN_KEY" => Some("k".repeat(32)),
                "LAKE_OPENFGA_URL" => Some("http://fga".to_string()),
                "LAKE_AI_GATEWAY_ALLOWED_ORIGINS" => Some(origins.to_string()),
                _ => None,
            }
        };
        let c = AiGatewayConfig::from_env(&with("http://localhost:3470,http://*.localhost:3470"))
            .unwrap();
        assert!(c.cors.allows("http://localhost:3470"));
        assert!(c.cors.allows("http://analytics-x7k2qp.localhost:3470"));
        assert!(!c.cors.allows("http://dev.admin.localhost:3470"));
        assert!(AiGatewayConfig::from_env(&with("http://a.*.localhost:3470")).is_err());
    }
}
