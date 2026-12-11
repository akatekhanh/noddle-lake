//! Typed gateway configuration from the environment. Fails fast at startup.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
}

#[derive(Clone, PartialEq)]
pub struct GatewayConfig {
    pub listen: String,
    /// HMAC key of data tokens; never printed.
    pub data_token_key: Vec<u8>,
    pub openfga_url: String,
    pub openfga_store: String,
    pub clickhouse_url: String,
    /// The metastore, for resolvePolicies.
    pub metastore_url: String,
    /// Where the agent keeps the read-only users' passwords.
    pub serving_secret_dir: PathBuf,
}

impl std::fmt::Debug for GatewayConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayConfig")
            .field("listen", &self.listen)
            .field("openfga_url", &self.openfga_url)
            .field("clickhouse_url", &self.clickhouse_url)
            .field("metastore_url", &self.metastore_url)
            .finish_non_exhaustive()
    }
}

impl GatewayConfig {
    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |key: &'static str| env(key).filter(|v| !v.is_empty());
        let or = |key: &'static str, default: &str| get(key).unwrap_or_else(|| default.into());
        Ok(Self {
            listen: or("LAKE_GATEWAY_LISTEN", "127.0.0.1:8485"),
            data_token_key: get("LAKE_DATA_TOKEN_KEY")
                .ok_or(ConfigError::Missing("LAKE_DATA_TOKEN_KEY"))?
                .into_bytes(),
            openfga_url: get("LAKE_OPENFGA_URL").ok_or(ConfigError::Missing("LAKE_OPENFGA_URL"))?,
            openfga_store: or("LAKE_OPENFGA_STORE", "noddle-lake"),
            clickhouse_url: or("LAKE_CLICKHOUSE_URL", "http://127.0.0.1:8123"),
            metastore_url: or("LAKE_METASTORE_URL", "http://127.0.0.1:8480"),
            serving_secret_dir: or("LAKE_SERVING_SECRET_DIR", ".local/serving-secrets").into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_the_token_key_and_hides_it() {
        let env = |k: &str| match k {
            "LAKE_DATA_TOKEN_KEY" => Some("very-secret".to_string()),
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
    }
}
