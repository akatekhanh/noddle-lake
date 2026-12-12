//! Typed agent configuration from the environment. Fails fast at startup.

use lake_oltp::adapters::ServerConfig;
use std::net::SocketAddr;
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

/// The data plane's storage identities (hybrid). In saas the metastore holds
/// them; in hybrid only the agent does (AC-HYB-01).
#[derive(Clone, PartialEq)]
pub struct StorageIdentity {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// Writes and reads the Iceberg metadata files the metastore relays.
    pub access_key: String,
    pub secret_key: String,
    /// Parent identity of STS AssumeRole for minted credentials.
    pub sts_endpoint: String,
    pub sts_access_key: String,
    pub sts_secret_key: String,
    pub role_arn: String,
}

impl std::fmt::Debug for StorageIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageIdentity")
            .field("endpoint", &self.endpoint)
            .field("bucket", &self.bucket)
            .field("sts_endpoint", &self.sts_endpoint)
            .finish_non_exhaustive()
    }
}

/// Hybrid settings (LAKE_DEPLOYMENT_MODE=hybrid).
#[derive(Clone, Debug, PartialEq)]
pub struct HybridConfig {
    /// The loopback-only catalog proxy for this agent's workers
    /// (LAKE_AGENT_CATALOG_PROXY, a port or 127.0.0.1:port; 0 = any free port).
    pub proxy_listen: SocketAddr,
    /// The control plane's grant verification key, an Ed25519 SPKI PEM file
    /// (LAKE_GRANT_PUBLIC_KEY). Configuration only, never from the stream.
    pub grant_public_key: PathBuf,
    pub storage: StorageIdentity,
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
    /// The OLTP Postgres server (LAKE_OLTP_*); without it the agent runs no
    /// OLTP job kinds. Stays in the data plane (P-BOUNDARY-01).
    pub oltp: Option<ServerConfig>,
    /// Where database backups go when the agent holds no storage identity
    /// (LAKE_OLTP_BACKUP_DIR); in hybrid they go to its bucket.
    pub backup_dir: PathBuf,
    /// e2e only: `exit_after_lake_commit` makes the agent die between a
    /// change feed's lake commit and its slot advance.
    pub test_fault: Option<String>,
    /// Set in hybrid: the agent mints storage credentials and serves the
    /// metadata relay; workers use its catalog proxy.
    pub hybrid: Option<HybridConfig>,
    /// The data plane's AI gateway, for vector_sync embeddings
    /// (LAKE_AI_GATEWAY_URL; phase 10).
    pub ai_gateway_url: String,
    /// The AI gateway's payload log (LAKE_AI_GATEWAY_PAYLOAD_DIR), read by
    /// ai.gateway_requests exports; None: this plane keeps none.
    pub payload_dir: Option<PathBuf>,
    /// The query gateway's statement log (LAKE_GATEWAY_HISTORY_DIR, the
    /// gateway's own default), read by query.history exports and written
    /// with the statements of sql jobs.
    pub history_dir: PathBuf,
    /// The data plane's secret store (LAKE_SECRET_STORE_DIR, the gateways'
    /// default): stream_ingest jobs read a KAFKA connection's sasl_password.
    pub secret_dir: PathBuf,
    /// Its key file (LAKE_SECRET_STORE_KEY_FILE); unset, no secret is read.
    pub secret_key_file: Option<PathBuf>,
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn get(env: Env<'_>, key: &str) -> Option<String> {
    env(key).filter(|v| !v.is_empty())
}

fn need(env: Env<'_>, key: &'static str) -> Result<String, ConfigError> {
    get(env, key).ok_or(ConfigError::Missing(key))
}

/// A port, or `127.0.0.1:port`. Anything but loopback is refused: the agent
/// never listens on a non-loopback address (P-BOUNDARY-01).
pub fn proxy_address(raw: &str) -> Result<SocketAddr, ConfigError> {
    let invalid = || ConfigError::Invalid {
        key: "LAKE_AGENT_CATALOG_PROXY",
        value: raw.to_string(),
    };
    let address = match raw.parse::<u16>() {
        Ok(port) => SocketAddr::from(([127, 0, 0, 1], port)),
        Err(_) => raw.parse::<SocketAddr>().map_err(|_| invalid())?,
    };
    if address.ip().is_loopback() && address.is_ipv4() {
        Ok(address)
    } else {
        Err(invalid())
    }
}

fn storage_identity(env: Env<'_>) -> Result<StorageIdentity, ConfigError> {
    let endpoint = need(env, "LAKE_S3_ENDPOINT")?;
    let access_key = need(env, "LAKE_S3_ACCESS_KEY")?;
    let secret_key = need(env, "LAKE_S3_SECRET_KEY")?;
    let or = |key: &str, default: &str| get(env, key).unwrap_or_else(|| default.to_string());
    Ok(StorageIdentity {
        region: or("LAKE_S3_REGION", "us-east-1"),
        bucket: or("LAKE_S3_BUCKET", "lake"),
        sts_endpoint: or("LAKE_STS_ENDPOINT", &endpoint),
        sts_access_key: or("LAKE_STS_ACCESS_KEY", &access_key),
        sts_secret_key: or("LAKE_STS_SECRET_KEY", &secret_key),
        role_arn: or(
            "LAKE_STS_ROLE_ARN",
            "arn:aws:iam::000000000000:role/lake-vending",
        ),
        endpoint,
        access_key,
        secret_key,
    })
}

/// None in saas (the default) and byoc (a dedicated deployment's own data
/// plane: its metastore vends credentials, as in saas); the hybrid settings
/// otherwise.
fn hybrid_from_env(env: Env<'_>) -> Result<Option<HybridConfig>, ConfigError> {
    let mode = get(env, "LAKE_DEPLOYMENT_MODE").unwrap_or_else(|| "saas".into());
    match mode.as_str() {
        "saas" | "byoc" => return Ok(None),
        "hybrid" => {}
        _ => {
            return Err(ConfigError::Invalid {
                key: "LAKE_DEPLOYMENT_MODE",
                value: mode,
            });
        }
    }
    let proxy = get(env, "LAKE_AGENT_CATALOG_PROXY").unwrap_or_else(|| "8492".into());
    Ok(Some(HybridConfig {
        proxy_listen: proxy_address(&proxy)?,
        grant_public_key: need(env, "LAKE_GRANT_PUBLIC_KEY")?.into(),
        storage: storage_identity(env)?,
    }))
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
            oltp: ServerConfig::from_env(env).map_err(|e| ConfigError::Invalid {
                key: e.key,
                value: "<redacted>".into(),
            })?,
            backup_dir: or("LAKE_OLTP_BACKUP_DIR", ".local/oltp-backups").into(),
            test_fault: get("LAKE_AGENT_TEST_FAULT"),
            hybrid: hybrid_from_env(env)?,
            ai_gateway_url: or("LAKE_AI_GATEWAY_URL", "http://127.0.0.1:8487")
                .trim_end_matches('/')
                .to_string(),
            payload_dir: get("LAKE_AI_GATEWAY_PAYLOAD_DIR").map(PathBuf::from),
            history_dir: or("LAKE_GATEWAY_HISTORY_DIR", ".local/gateway/history").into(),
            secret_dir: or("LAKE_SECRET_STORE_DIR", ".local/run/secrets").into(),
            secret_key_file: get("LAKE_SECRET_STORE_KEY_FILE").map(PathBuf::from),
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
        assert_eq!(c.ai_gateway_url, "http://127.0.0.1:8487");
        assert!(!format!("{c:?}").contains("pw-value"));
        assert!(c.oltp.is_none(), "no OLTP server unless configured");
        let c = AgentConfig::from_env(&env(&[("LAKE_OLTP_PASSWORD", "oltp-secret")])).unwrap();
        assert!(c.oltp.is_some());
        assert!(!format!("{c:?}").contains("oltp-secret"));
    }

    #[test]
    fn hybrid_needs_a_key_and_storage_and_proxies_on_loopback_only() {
        assert!(AgentConfig::from_env(&env(&[])).unwrap().hybrid.is_none());
        let byoc = AgentConfig::from_env(&env(&[("LAKE_DEPLOYMENT_MODE", "byoc")])).unwrap();
        assert!(byoc.hybrid.is_none(), "a byoc data plane behaves like saas");
        assert!(AgentConfig::from_env(&env(&[("LAKE_DEPLOYMENT_MODE", "cloud")])).is_err());
        const HYBRID: &[(&str, &str)] = &[
            ("LAKE_DEPLOYMENT_MODE", "hybrid"),
            ("LAKE_GRANT_PUBLIC_KEY", "grant.pem"),
            ("LAKE_S3_ENDPOINT", "http://127.0.0.1:9100"),
            ("LAKE_S3_ACCESS_KEY", "ak"),
            ("LAKE_S3_SECRET_KEY", "s3-secret"),
            ("LAKE_STS_SECRET_KEY", "sts-secret"),
        ];
        let c = AgentConfig::from_env(&env(HYBRID)).unwrap();
        let h = c.hybrid.clone().unwrap();
        assert_eq!(h.proxy_listen, "127.0.0.1:8492".parse().unwrap());
        assert_eq!(h.storage.sts_access_key, "ak");
        let shown = format!("{c:?}");
        assert!(!shown.contains("s3-secret") && !shown.contains("sts-secret"));
        assert!(AgentConfig::from_env(&env(&HYBRID[..2])).is_err());
        assert!(proxy_address("0.0.0.0:8492").is_err());
        assert!(proxy_address("10.0.0.1:8492").is_err());
        assert!(proxy_address("[::]:8492").is_err());
        assert_eq!(proxy_address("0").unwrap().port(), 0);
        assert!(proxy_address("127.0.0.1:9").is_ok());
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
