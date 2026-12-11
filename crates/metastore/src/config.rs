//! Configuration from the environment (P-SECRET-01: nothing secret in code).

use std::net::SocketAddr;

use anyhow::{Context, Result, bail};

#[derive(Clone, Debug)]
pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
}

#[derive(Clone, Debug)]
pub struct StsConfig {
    pub endpoint: String,
    pub access_key: String,
    pub secret_key: String,
    pub role_arn: String,
    /// Lifetime of vended credentials; capped at one hour (AC-CRED-01).
    pub duration_secs: u32,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub openfga_url: String,
    pub s3: S3Config,
    pub sts: StsConfig,
    pub dev_auth: bool,
    pub metastore_admins: Vec<String>,
    pub listen: SocketAddr,
    /// Upper bound on candidates examined per list request before an (possibly
    /// empty) page is returned with a continuation token (AC-LIST-01).
    pub list_scan_budget: usize,
}

fn var(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("environment variable {name} is not set"))
}

fn var_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let listen: SocketAddr = var_or("LAKE_LISTEN", "127.0.0.1:8480")
            .parse()
            .context("LAKE_LISTEN must be host:port")?;
        let dev_auth = std::env::var("LAKE_DEV_AUTH").is_ok_and(|v| v == "1");
        let openfga_url = match std::env::var("LAKE_OPENFGA_URL") {
            Ok(v) if !v.is_empty() => v,
            _ => bail!("LAKE_OPENFGA_URL is required (the HTTP API; gRPC is not used yet)"),
        };
        let s3 = S3Config {
            endpoint: var("LAKE_S3_ENDPOINT")?,
            region: var_or("LAKE_S3_REGION", "us-east-1"),
            bucket: var_or("LAKE_S3_BUCKET", "lake"),
            access_key: var("LAKE_S3_ACCESS_KEY")?,
            secret_key: var("LAKE_S3_SECRET_KEY")?,
        };
        let duration_secs: u32 = var_or("LAKE_CRED_TTL_SECS", "3600")
            .parse()
            .context("LAKE_CRED_TTL_SECS")?;
        let sts = StsConfig {
            endpoint: var_or("LAKE_STS_ENDPOINT", &s3.endpoint),
            access_key: var_or("LAKE_STS_ACCESS_KEY", &s3.access_key),
            secret_key: var_or("LAKE_STS_SECRET_KEY", &s3.secret_key),
            role_arn: var_or(
                "LAKE_STS_ROLE_ARN",
                "arn:aws:iam::000000000000:role/lake-vending",
            ),
            duration_secs: duration_secs.clamp(900, 3600),
        };
        let metastore_admins = var_or("LAKE_METASTORE_ADMINS", "")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        let list_scan_budget = var_or("LAKE_LIST_SCAN_BUDGET", "1000")
            .parse()
            .context("LAKE_LIST_SCAN_BUDGET")?;
        let cfg = Config {
            database_url: var("LAKE_DATABASE_URL")?,
            openfga_url,
            s3,
            sts,
            dev_auth,
            metastore_admins,
            listen,
            list_scan_budget,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// ADR-016 default: static development tokens are never deployable, so
    /// they are refused on anything but a loopback listener.
    pub fn validate(&self) -> Result<()> {
        if self.dev_auth && !self.listen.ip().is_loopback() {
            bail!(
                "LAKE_DEV_AUTH=1 is only allowed with a loopback LAKE_LISTEN (got {})",
                self.listen
            );
        }
        if !self.dev_auth {
            bail!(
                "no authentication is configured: set LAKE_DEV_AUTH=1 for local development (ADR-016 is open)"
            );
        }
        if self.list_scan_budget == 0 {
            bail!("LAKE_LIST_SCAN_BUDGET must be positive");
        }
        Ok(())
    }
}
