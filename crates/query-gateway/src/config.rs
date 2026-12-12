//! Typed gateway configuration from the environment. Fails fast at startup.

use crate::adapters::cors::CorsPolicy;
use crate::domain::token::MIN_KEY_BYTES;
use std::path::PathBuf;
use uuid::Uuid;

pub mod statements;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("{0} must be at least {1} bytes")]
    ShortKey(&'static str, usize),
    #[error("{0} must be a UUID")]
    NotUuid(&'static str),
    #[error("{0} has an invalid value")]
    Invalid(&'static str),
    #[error(transparent)]
    Origins(#[from] crate::adapters::cors::OriginError),
}

#[derive(Clone, PartialEq)]
pub struct GatewayConfig {
    pub listen: String,
    /// HMAC key of data tokens; never printed.
    pub data_token_key: Vec<u8>,
    /// OpenFGA; the store is the caller's account's, named by the data token.
    pub openfga_url: String,
    /// `LAKE_OPENFGA_STORE`: name of the bootstrap account's store. When
    /// set, a token without account claims is that account's (until the
    /// phase-5 metastore issues them); unset, such a token is refused.
    pub openfga_store: Option<String>,
    /// `LAKE_GATEWAY_ACCOUNT_ID`: when set, the only account served (a byoc
    /// deployment or a hybrid data plane serves exactly one account).
    pub account_id: Option<Uuid>,
    pub clickhouse_url: String,
    /// The metastore, for resolvePolicies.
    pub metastore_url: String,
    /// Where the agent keeps the read-only users' passwords.
    pub serving_secret_dir: PathBuf,
    /// Browser origins allowed to call the gateway (`LAKE_GATEWAY_ALLOWED_ORIGINS`,
    /// comma-separated exact origins and `scheme://*.<domain>[:port]`
    /// workspace-host patterns); empty sends no CORS headers.
    pub cors: CorsPolicy,
    /// Warehouse statements and database credentials.
    pub statements: statements::StatementConfig,
    /// The data plane's secret store (`LAKE_SECRET_STORE_DIR`).
    pub secret_dir: PathBuf,
    /// File holding the store's 32-byte key, hex or base64
    /// (`LAKE_SECRET_STORE_KEY_FILE`); unset, no secret is stored.
    pub secret_key_file: Option<PathBuf>,
    /// Seconds between sweeps of deleted scopes' and connections' values
    /// (`LAKE_SECRET_SWEEP_SECS`, default 60; 0 = off).
    pub secret_sweep_secs: u64,
    /// Seconds between claims of foreign catalog listings (ADR-032;
    /// `LAKE_FOREIGN_SYNC_SECS`, default 5; 0 = off).
    pub foreign_sync_secs: u64,
}

impl std::fmt::Debug for GatewayConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayConfig")
            .field("listen", &self.listen)
            .field("openfga_url", &self.openfga_url)
            .field("openfga_store", &self.openfga_store)
            .field("account_id", &self.account_id)
            .field("clickhouse_url", &self.clickhouse_url)
            .field("metastore_url", &self.metastore_url)
            .field("cors", &self.cors)
            .field("statements", &self.statements)
            .field("secret_dir", &self.secret_dir)
            .field("secret_key_file", &self.secret_key_file.is_some())
            .field("secret_sweep_secs", &self.secret_sweep_secs)
            .field("foreign_sync_secs", &self.foreign_sync_secs)
            .finish_non_exhaustive()
    }
}

impl GatewayConfig {
    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |key: &'static str| env(key).filter(|v| !v.is_empty());
        let or = |key: &'static str, default: &str| get(key).unwrap_or_else(|| default.into());
        let metastore_url = or("LAKE_METASTORE_URL", "http://127.0.0.1:8480");
        Ok(Self {
            statements: statements::StatementConfig::from_env(env, &metastore_url)?,
            listen: or("LAKE_GATEWAY_LISTEN", "127.0.0.1:8485"),
            data_token_key: data_token_key(get("LAKE_DATA_TOKEN_KEY"))?,
            openfga_url: get("LAKE_OPENFGA_URL").ok_or(ConfigError::Missing("LAKE_OPENFGA_URL"))?,
            openfga_store: get("LAKE_OPENFGA_STORE"),
            account_id: account_id(get("LAKE_GATEWAY_ACCOUNT_ID"))?,
            clickhouse_url: or("LAKE_CLICKHOUSE_URL", "http://127.0.0.1:8123"),
            metastore_url,
            serving_secret_dir: or("LAKE_SERVING_SECRET_DIR", ".local/serving-secrets").into(),
            cors: CorsPolicy::parse(&or("LAKE_GATEWAY_ALLOWED_ORIGINS", ""))?,
            secret_dir: or("LAKE_SECRET_STORE_DIR", ".local/run/secrets").into(),
            secret_key_file: get("LAKE_SECRET_STORE_KEY_FILE").map(PathBuf::from),
            secret_sweep_secs: seconds(get("LAKE_SECRET_SWEEP_SECS"), 60)?,
            foreign_sync_secs: seconds(get("LAKE_FOREIGN_SYNC_SECS"), 5)?,
        })
    }
}

/// A whole number of seconds, or the default when unset.
fn seconds(value: Option<String>, default: u64) -> Result<u64, ConfigError> {
    value.map_or(Ok(default), |v| {
        v.trim()
            .parse()
            .map_err(|_| ConfigError::Invalid("LAKE_SECRET_SWEEP_SECS"))
    })
}

/// The pinned account, if any.
fn account_id(value: Option<String>) -> Result<Option<Uuid>, ConfigError> {
    value
        .map(|v| {
            Uuid::parse_str(v.trim()).map_err(|_| ConfigError::NotUuid("LAKE_GATEWAY_ACCOUNT_ID"))
        })
        .transpose()
}

/// The data-token HMAC key: required, and never shorter than
/// `token::MIN_KEY_BYTES`.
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
    fn needs_the_token_key_and_hides_it() {
        let env = |k: &str| match k {
            "LAKE_DATA_TOKEN_KEY" => Some("very-secret-very-secret-very-secret".to_string()),
            "LAKE_OPENFGA_URL" => Some("http://fga".to_string()),
            _ => None,
        };
        let c = GatewayConfig::from_env(&env).unwrap();
        assert_eq!(c.listen, "127.0.0.1:8485");
        assert_eq!(c.metastore_url, "http://127.0.0.1:8480");
        assert!(!format!("{c:?}").contains("very-secret"));
        assert_eq!(
            GatewayConfig::from_env(&|_| None),
            Err(ConfigError::Missing("LAKE_DATA_TOKEN_KEY"))
        );
        assert!(!c.cors.is_enabled());
        assert_eq!(c.account_id, None, "not pinned by default");
        assert_eq!(c.openfga_store, None, "no bootstrap store by default");
        assert_eq!(c.secret_key_file, None, "no secret store by default");
        assert_eq!(c.secret_dir, PathBuf::from(".local/run/secrets"));
        assert_eq!(c.secret_sweep_secs, 60);
        let off = |k: &str| match k {
            "LAKE_SECRET_SWEEP_SECS" => Some("0".to_string()),
            _ => env(k),
        };
        assert_eq!(GatewayConfig::from_env(&off).unwrap().secret_sweep_secs, 0);
        let bad = |k: &str| match k {
            "LAKE_SECRET_SWEEP_SECS" => Some("soon".to_string()),
            _ => env(k),
        };
        assert_eq!(
            GatewayConfig::from_env(&bad),
            Err(ConfigError::Invalid("LAKE_SECRET_SWEEP_SECS"))
        );
    }

    #[test]
    fn reads_the_pinned_account() {
        let with = |account: &'static str| {
            move |k: &str| match k {
                "LAKE_DATA_TOKEN_KEY" => Some("k".repeat(32)),
                "LAKE_OPENFGA_URL" => Some("x".to_string()),
                "LAKE_GATEWAY_ACCOUNT_ID" => Some(account.to_string()),
                _ => None,
            }
        };
        let id = "6f1c1f9e-1b7a-4c1e-9d43-0d3c2e1a7b10";
        let c = GatewayConfig::from_env(&with(id)).unwrap();
        assert_eq!(c.account_id.map(|a| a.to_string()).as_deref(), Some(id));
        assert_eq!(
            GatewayConfig::from_env(&with("dev")),
            Err(ConfigError::NotUuid("LAKE_GATEWAY_ACCOUNT_ID"))
        );
    }

    #[test]
    fn refuses_a_short_token_key() {
        let env = |k: &str| match k {
            "LAKE_DATA_TOKEN_KEY" => Some("x".repeat(31)),
            "LAKE_OPENFGA_URL" => Some("http://fga".to_string()),
            _ => None,
        };
        assert_eq!(
            GatewayConfig::from_env(&env),
            Err(ConfigError::ShortKey("LAKE_DATA_TOKEN_KEY", 32))
        );
    }

    #[test]
    fn reads_the_origin_allowlist_and_refuses_a_wildcard() {
        let with = |origins: &'static str| {
            move |k: &str| match k {
                "LAKE_DATA_TOKEN_KEY" => Some("k".repeat(32)),
                "LAKE_OPENFGA_URL" => Some("x".to_string()),
                "LAKE_GATEWAY_ALLOWED_ORIGINS" => Some(origins.to_string()),
                _ => None,
            }
        };
        let c = GatewayConfig::from_env(&with("https://a.test,http://localhost:5173")).unwrap();
        assert!(c.cors.allows("https://a.test") && c.cors.allows("http://localhost:5173"));
        assert!(matches!(
            GatewayConfig::from_env(&with("*")),
            Err(ConfigError::Origins(_))
        ));
        let hosts = GatewayConfig::from_env(&with("http://*.localhost:3470")).unwrap();
        assert!(hosts.cors.allows("http://sales-eu.localhost:3470"));
        assert!(!hosts.cors.allows("http://localhost:3470"));
    }
}
