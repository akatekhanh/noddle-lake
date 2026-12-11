//! Typed agent configuration from the environment. Fails fast at startup.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("{key} has an invalid value: {value}")]
    Invalid { key: &'static str, value: String },
}

/// The agent's client certificate and the CA that signs the control plane's.
#[derive(Clone, Debug, PartialEq)]
pub struct TlsFiles {
    pub ca: PathBuf,
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Clone, PartialEq)]
pub struct ClickHouseConfig {
    pub url: String,
    pub user: String,
    /// Admin password of the serving engine; stays in the data plane.
    pub password: String,
}

impl std::fmt::Debug for ClickHouseConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClickHouseConfig")
            .field("url", &self.url)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentConfig {
    /// AgentControl endpoint, e.g. https://localhost:8490.
    pub control_url: String,
    pub tls: TlsFiles,
    /// The metastore's HTTP base (Iceberg REST for workers, UC for lookups).
    pub metastore_url: String,
    pub worker_bin: PathBuf,
    pub worker_extension_dir: Option<PathBuf>,
    pub slots: u32,
    /// One scratch directory per job attempt lives under it.
    pub work_root: PathBuf,
    pub clickhouse: ClickHouseConfig,
    /// Passwords of the per-workspace read-only serving users.
    pub serving_secret_dir: PathBuf,
}

impl AgentConfig {
    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |key: &'static str| env(key).filter(|v| !v.is_empty());
        let need = |key: &'static str| get(key).ok_or(ConfigError::Missing(key));
        let or = |key: &'static str, default: &str| get(key).unwrap_or_else(|| default.into());
        let slots_text = or("LAKE_AGENT_SLOTS", "2");
        let slots = slots_text
            .parse()
            .ok()
            .filter(|n| *n > 0)
            .ok_or(ConfigError::Invalid {
                key: "LAKE_AGENT_SLOTS",
                value: slots_text,
            })?;
        Ok(Self {
            control_url: or("LAKE_CONTROL_URL", "https://localhost:8490"),
            tls: TlsFiles {
                ca: need("LAKE_AGENT_TLS_CA")?.into(),
                cert: need("LAKE_AGENT_TLS_CERT")?.into(),
                key: need("LAKE_AGENT_TLS_KEY")?.into(),
            },
            metastore_url: or("LAKE_METASTORE_URL", "http://127.0.0.1:8480")
                .trim_end_matches('/')
                .to_string(),
            worker_bin: get("LAKE_WORKER_BIN").map_or_else(default_worker_bin, PathBuf::from),
            worker_extension_dir: get("LAKE_WORKER_EXTENSION_DIR").map(PathBuf::from),
            slots,
            work_root: get("LAKE_AGENT_WORK_DIR").map_or_else(
                || std::env::temp_dir().join(format!("lake-agent-{}", std::process::id())),
                PathBuf::from,
            ),
            clickhouse: ClickHouseConfig {
                url: or("LAKE_CLICKHOUSE_URL", "http://127.0.0.1:8123"),
                user: or("LAKE_CLICKHOUSE_USER", "lake_admin"),
                password: need("LAKE_CLICKHOUSE_PASSWORD")?,
            },
            serving_secret_dir: or("LAKE_SERVING_SECRET_DIR", ".local/serving-secrets").into(),
        })
    }
}

/// `lake-worker` next to this binary.
fn default_worker_bin() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("lake-worker")))
        .unwrap_or_else(|| PathBuf::from("lake-worker"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(extra: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            let base = [
                ("LAKE_AGENT_TLS_CA", "ca.pem"),
                ("LAKE_AGENT_TLS_CERT", "a.pem"),
                ("LAKE_AGENT_TLS_KEY", "a-key.pem"),
                ("LAKE_CLICKHOUSE_PASSWORD", "pw-value"),
            ];
            base.iter()
                .chain(extra)
                .rev()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn defaults_and_redaction() {
        let c = AgentConfig::from_env(&env(&[])).unwrap();
        assert_eq!(c.control_url, "https://localhost:8490");
        assert_eq!(c.slots, 2);
        assert!(!format!("{c:?}").contains("pw-value"));
    }

    #[test]
    fn fails_fast() {
        let missing = |k: &str| {
            (!matches!(k, "LAKE_AGENT_TLS_CA" | "LAKE_AGENT_SLOTS")).then(|| "x".to_string())
        };
        assert_eq!(
            AgentConfig::from_env(&missing),
            Err(ConfigError::Missing("LAKE_AGENT_TLS_CA"))
        );
        assert!(AgentConfig::from_env(&env(&[("LAKE_AGENT_SLOTS", "0")])).is_err());
    }
}
