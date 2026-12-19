//! Configuration from the environment (P-SECRET-01: nothing secret in code).

use std::net::SocketAddr;

use anyhow::{Context, Result, bail};
use uuid::Uuid;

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

/// Agent stream server (contracts/agent.proto); enabled when the TLS files are set.
#[derive(Clone, Debug)]
pub struct AgentConfig {
    pub listen: SocketAddr,
    pub cert: String,
    pub key: String,
    pub ca: String,
}

/// Scheduler and serving settings (phase 2).
#[derive(Clone, Debug)]
pub struct SchedulerConfig {
    pub agent: Option<AgentConfig>,
    /// HMAC key of `job:` catalog tokens (required with the agent server).
    pub token_key: Option<String>,
    /// HMAC key of query-gateway data tokens.
    pub data_token_key: Option<String>,
    pub gateway_url: String,
    /// The AI gateway's base URL handed out with data tokens (phase 10).
    pub ai_gateway_url: String,
    pub lease_secs: i64,
    pub job_token_ttl_secs: i64,
    /// LAKE_SYSTEM_EXPORT_INTERVAL_SECS (default 300; 0 = no system-table export).
    pub system_export_interval_secs: u64,
    /// LAKE_AUDIT_RETENTION_DAYS (default 90, at least 1).
    pub audit_retention_days: i64,
    /// LAKE_WORKFLOW_TICK_SECS (default 2; 0 = no workflow triggers or runs).
    pub workflow_tick_secs: u64,
    /// LAKE_VECTOR_FOLLOW_SECS (default 30; 0 = continuous indexes do not
    /// follow their sources).
    pub vector_follow_secs: u64,
}

/// Where the planes run (ADR-002); LAKE_DEPLOYMENT_MODE, default saas.
pub use crate::domain::DeploymentMode;

/// How the metastore reaches table storage.
#[derive(Clone, Debug)]
pub enum StorageConfig {
    /// saas and byoc: the metastore holds the S3 and STS identities (a saas
    /// process may also host hybrid accounts, Config.hybrid_grant_key).
    Direct { s3: S3Config, sts: StsConfig },
    /// hybrid: no storage credential at all (AC-HYB-01). Grants are signed
    /// with this Ed25519 key (LAKE_GRANT_SIGNING_KEY, a PKCS#8 PEM file) and
    /// metadata files are relayed to an agent.
    Hybrid { grant_signing_key: String },
}

/// Candidates a list request checks before it returns a page (possibly
/// short, with a token). 200 cold checks take about 1.2 s against the dev
/// store (R-15); 1000 took 5-6 s and starved concurrent writes.
const DEFAULT_LIST_SCAN_BUDGET: &str = "200";

/// Settings a hybrid metastore must not have: any of them would put a
/// storage endpoint or identity in the control plane. LAKE_S3_BUCKET stays
/// allowed: the bucket name is part of every table location (M1).
pub const HYBRID_FORBIDDEN: &[&str] = &[
    "LAKE_S3_ENDPOINT",
    "LAKE_S3_REGION",
    "LAKE_S3_ACCESS_KEY",
    "LAKE_S3_SECRET_KEY",
    "LAKE_STS_ENDPOINT",
    "LAKE_STS_ACCESS_KEY",
    "LAKE_STS_SECRET_KEY",
    "LAKE_STS_ROLE_ARN",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
];

/// The forbidden settings that are set (empty means none).
pub fn hybrid_violations(get: &dyn Fn(&str) -> Option<String>) -> Vec<&'static str> {
    HYBRID_FORBIDDEN
        .iter()
        .copied()
        .filter(|key| get(key).is_some_and(|v| !v.is_empty()))
        .collect()
}

/// A byoc deployment's link to the platform plane (offerings.byoc).
#[derive(Clone, Debug)]
pub struct PlatformLinkConfig {
    /// LAKE_PLATFORM_URL: the platform's metastore base URL.
    pub url: String,
    /// LAKE_DEPLOYMENT_ACCOUNT_ID: the account this deployment serves.
    pub account_id: Uuid,
    /// LAKE_DEPLOYMENT_TOKEN_FILE: holds the deployment token (never env).
    pub token_file: String,
    /// LAKE_PLATFORM_PULL_SECS (default 60).
    pub pull_secs: u64,
}

/// Tenancy settings (phase 5, ADR-024).
#[derive(Clone, Debug)]
pub struct TenancyConfig {
    /// LAKE_PLATFORM_ADMINS: names a `devplatform:` token may carry.
    pub platform_admins: Vec<String>,
    /// Phase 11 staff roles: LAKE_PLATFORM_BILLING_ADMINS,
    /// LAKE_PLATFORM_SUPPORT, LAKE_PLATFORM_VIEWERS (comma-separated).
    pub billing_admins: Vec<String>,
    pub support_staff: Vec<String>,
    pub platform_viewers: Vec<String>,
    /// LAKE_PLATFORM_OPS_SECS (default 60; 0 = no usage rollup, agent
    /// snapshot or closure pass).
    pub ops_tick_secs: u64,
    /// LAKE_ACCOUNT_NAME (default dev): the bootstrap account.
    pub account_name: String,
    /// LAKE_MANAGED_AGENTS: identities of the managed data plane's agents.
    pub managed_agents: Vec<String>,
    /// byoc only.
    pub platform: Option<PlatformLinkConfig>,
}

fn tenancy_from_env(mode: DeploymentMode) -> Result<TenancyConfig> {
    let platform = match mode {
        DeploymentMode::Byoc => Some(PlatformLinkConfig {
            url: var("LAKE_PLATFORM_URL").context("a byoc deployment pulls from the platform")?,
            account_id: Uuid::parse_str(&var("LAKE_DEPLOYMENT_ACCOUNT_ID")?)
                .context("LAKE_DEPLOYMENT_ACCOUNT_ID must be the account's uuid")?,
            token_file: var("LAKE_DEPLOYMENT_TOKEN_FILE")?,
            pull_secs: var_or("LAKE_PLATFORM_PULL_SECS", "60")
                .parse()
                .context("LAKE_PLATFORM_PULL_SECS")?,
        }),
        DeploymentMode::Saas | DeploymentMode::Hybrid => None,
    };
    Ok(TenancyConfig {
        platform_admins: list("LAKE_PLATFORM_ADMINS"),
        billing_admins: list("LAKE_PLATFORM_BILLING_ADMINS"),
        support_staff: list("LAKE_PLATFORM_SUPPORT"),
        platform_viewers: list("LAKE_PLATFORM_VIEWERS"),
        ops_tick_secs: var_or("LAKE_PLATFORM_OPS_SECS", "60")
            .parse()
            .context("LAKE_PLATFORM_OPS_SECS")?,
        account_name: var_or("LAKE_ACCOUNT_NAME", "dev"),
        managed_agents: list("LAKE_MANAGED_AGENTS"),
        platform,
    })
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Service logins or the superuser fallback (ADR-036 default).
    pub database: crate::adapters::postgres::DatabaseConfig,
    pub openfga_url: String,
    pub mode: DeploymentMode,
    /// Bucket of managed table locations.
    pub bucket: String,
    /// Lifetime of vended credentials or grants; 900..=3600 s (AC-CRED-01).
    pub cred_ttl_secs: u32,
    pub storage: StorageConfig,
    /// saas only (phase 5): LAKE_GRANT_SIGNING_KEY makes this process host
    /// hybrid accounts too - their grants are signed with it, their
    /// metadata relayed to their own agents.
    pub hybrid_grant_key: Option<String>,
    pub dev_auth: bool,
    pub metastore_admins: Vec<String>,
    /// Account admins (LAKE_ACCOUNT_ADMINS; defaults to the metastore admins).
    pub account_admins: Vec<String>,
    pub listen: SocketAddr,
    /// Base URL attached engines reach the catalog at (LAKE_PUBLIC_URL;
    /// default `http://<LAKE_LISTEN>`), shown by getComputeConnection.
    pub public_url: String,
    pub scheduler: SchedulerConfig,
    pub tenancy: TenancyConfig,
    /// Upper bound on candidates examined per list request before an (possibly
    /// empty) page is returned with a continuation token (AC-LIST-01). Each
    /// candidate is one OpenFGA check, so it bounds a list request's cost
    /// whatever the number of objects; default DEFAULT_LIST_SCAN_BUDGET.
    pub list_scan_budget: usize,
    /// Sign-in (ADR-016): platform token keys, the identity provider.
    pub auth: crate::adapters::identity_provider::AuthConfig,
}

fn var(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("environment variable {name} is not set"))
}

fn opt(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn list(name: &str) -> Vec<String> {
    var_or(name, "")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn scheduler_from_env() -> Result<SchedulerConfig> {
    let agent = match (
        opt("LAKE_AGENT_SERVER_TLS_CERT"),
        opt("LAKE_AGENT_SERVER_TLS_KEY"),
        opt("LAKE_AGENT_SERVER_TLS_CA"),
    ) {
        (Some(cert), Some(key), Some(ca)) => Some(AgentConfig {
            listen: var_or("LAKE_AGENT_LISTEN", "127.0.0.1:8490")
                .parse()
                .context("LAKE_AGENT_LISTEN must be host:port")?,
            cert,
            key,
            ca,
        }),
        (None, None, None) => None,
        _ => bail!(
            "set all of LAKE_AGENT_SERVER_TLS_CERT, LAKE_AGENT_SERVER_TLS_KEY and LAKE_AGENT_SERVER_TLS_CA, or none"
        ),
    };
    Ok(SchedulerConfig {
        agent,
        token_key: opt("LAKE_TOKEN_KEY"),
        data_token_key: opt("LAKE_DATA_TOKEN_KEY"),
        gateway_url: var_or("LAKE_GATEWAY_URL", "http://localhost:8485"),
        ai_gateway_url: var_or("LAKE_AI_GATEWAY_URL", "http://localhost:8487"),
        lease_secs: var_or("LAKE_AGENT_LEASE_SECS", "30")
            .parse()
            .context("LAKE_AGENT_LEASE_SECS")?,
        job_token_ttl_secs: var_or("LAKE_JOB_TOKEN_TTL_SECS", "3600")
            .parse()
            .context("LAKE_JOB_TOKEN_TTL_SECS")?,
        system_export_interval_secs: var_or("LAKE_SYSTEM_EXPORT_INTERVAL_SECS", "300")
            .parse()
            .context("LAKE_SYSTEM_EXPORT_INTERVAL_SECS")?,
        audit_retention_days: var_or("LAKE_AUDIT_RETENTION_DAYS", "90")
            .parse()
            .context("LAKE_AUDIT_RETENTION_DAYS")?,
        workflow_tick_secs: var_or("LAKE_WORKFLOW_TICK_SECS", "2")
            .parse()
            .context("LAKE_WORKFLOW_TICK_SECS")?,
        vector_follow_secs: var_or("LAKE_VECTOR_FOLLOW_SECS", "30")
            .parse()
            .context("LAKE_VECTOR_FOLLOW_SECS")?,
    })
}

fn var_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn deployment_mode() -> Result<DeploymentMode> {
    match var_or("LAKE_DEPLOYMENT_MODE", "saas").as_str() {
        "saas" => Ok(DeploymentMode::Saas),
        "hybrid" => Ok(DeploymentMode::Hybrid),
        "byoc" => Ok(DeploymentMode::Byoc),
        other => bail!("LAKE_DEPLOYMENT_MODE must be saas, hybrid or byoc (got {other})"),
    }
}

/// saas and byoc: the S3 and STS identities, both required.
fn direct_storage(bucket: &str, duration_secs: u32) -> Result<StorageConfig> {
    let s3 = S3Config {
        endpoint: var("LAKE_S3_ENDPOINT")?,
        region: var_or("LAKE_S3_REGION", "us-east-1"),
        bucket: bucket.to_string(),
        access_key: var("LAKE_S3_ACCESS_KEY")?,
        secret_key: var("LAKE_S3_SECRET_KEY")?,
    };
    let sts = StsConfig {
        endpoint: var_or("LAKE_STS_ENDPOINT", &s3.endpoint),
        access_key: var_or("LAKE_STS_ACCESS_KEY", &s3.access_key),
        secret_key: var_or("LAKE_STS_SECRET_KEY", &s3.secret_key),
        role_arn: var_or(
            "LAKE_STS_ROLE_ARN",
            "arn:aws:iam::000000000000:role/lake-vending",
        ),
        duration_secs,
    };
    Ok(StorageConfig::Direct { s3, sts })
}

/// hybrid: fail fast on any storage setting; the signing key is required.
fn hybrid_storage() -> Result<StorageConfig> {
    let set = hybrid_violations(&|k| std::env::var(k).ok());
    if !set.is_empty() {
        bail!(
            "LAKE_DEPLOYMENT_MODE=hybrid holds no storage credential: unset {}",
            set.join(", ")
        );
    }
    let grant_signing_key = var("LAKE_GRANT_SIGNING_KEY")
        .context("hybrid signs storage grants (run dev/pki.sh for a dev key)")?;
    Ok(StorageConfig::Hybrid { grant_signing_key })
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
        let mode = deployment_mode()?;
        let bucket = var_or("LAKE_S3_BUCKET", "lake");
        let cred_ttl_secs = var_or("LAKE_CRED_TTL_SECS", "3600")
            .parse::<u32>()
            .context("LAKE_CRED_TTL_SECS")?
            .clamp(900, 3600);
        let storage = match mode {
            DeploymentMode::Saas | DeploymentMode::Byoc => direct_storage(&bucket, cred_ttl_secs)?,
            DeploymentMode::Hybrid => hybrid_storage()?,
        };
        let metastore_admins = list("LAKE_METASTORE_ADMINS");
        let mut account_admins = list("LAKE_ACCOUNT_ADMINS");
        if account_admins.is_empty() {
            account_admins.clone_from(&metastore_admins);
        }
        let list_scan_budget = var_or("LAKE_LIST_SCAN_BUDGET", DEFAULT_LIST_SCAN_BUDGET)
            .parse()
            .context("LAKE_LIST_SCAN_BUDGET")?;
        let public_url = var_or("LAKE_PUBLIC_URL", &format!("http://{listen}"));
        let auth = crate::adapters::identity_provider::AuthConfig::from_env(&public_url)?;
        let cfg = Config {
            database: crate::adapters::postgres::DatabaseConfig::from_env()?,
            openfga_url,
            mode,
            bucket,
            cred_ttl_secs,
            hybrid_grant_key: (mode == DeploymentMode::Saas)
                .then(|| opt("LAKE_GRANT_SIGNING_KEY"))
                .flatten(),
            storage,
            dev_auth,
            metastore_admins,
            account_admins,
            public_url,
            listen,
            list_scan_budget,
            auth,
            scheduler: scheduler_from_env()?,
            tenancy: tenancy_from_env(mode)?,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// ADR-016: platform tokens from exchangeToken (LAKE_AUTH_SIGNING_KEY);
    /// static development tokens are never deployable, so they are refused
    /// on anything but a loopback listener.
    pub fn validate(&self) -> Result<()> {
        if self.dev_auth && !self.listen.ip().is_loopback() {
            bail!(
                "LAKE_DEV_AUTH=1 is only allowed with a loopback LAKE_LISTEN (got {})",
                self.listen
            );
        }
        self.auth.validate()?;
        if !self.dev_auth && !self.auth.signs_tokens() {
            bail!(
                "no authentication is configured: set LAKE_AUTH_SIGNING_KEY and LAKE_AUTH_OIDC_ISSUER (ADR-016), or LAKE_DEV_AUTH=1 on a loopback listener for local development"
            );
        }
        if self.mode == DeploymentMode::Hybrid && self.scheduler.agent.is_none() {
            bail!(
                "hybrid relays metadata over the agent stream: set LAKE_AGENT_SERVER_TLS_CERT, _KEY and _CA"
            );
        }
        crate::adapters::tokens::check_keys(
            self.scheduler.token_key.as_deref(),
            self.scheduler.data_token_key.as_deref(),
        )
        .map_err(anyhow::Error::msg)?;
        if self.scheduler.agent.is_some() && self.scheduler.token_key.is_none() {
            bail!("the agent server needs LAKE_TOKEN_KEY to sign job catalog tokens");
        }
        if self.scheduler.lease_secs < 3 {
            bail!("LAKE_AGENT_LEASE_SECS must be at least 3");
        }
        if self.list_scan_budget == 0 {
            bail!("LAKE_LIST_SCAN_BUDGET must be positive");
        }
        if self
            .tenancy
            .platform
            .as_ref()
            .is_some_and(|p| p.pull_secs == 0)
        {
            bail!("LAKE_PLATFORM_PULL_SECS must be positive");
        }
        crate::domain::tenancy::validate_account_name(&self.tenancy.account_name)
            .map_err(|e| anyhow::anyhow!("LAKE_ACCOUNT_NAME: {e}"))?;
        if self.scheduler.audit_retention_days < 1 {
            bail!("LAKE_AUDIT_RETENTION_DAYS must be at least 1");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_refuses_every_storage_setting_but_the_bucket_name() {
        let none = |_: &str| None;
        assert!(hybrid_violations(&none).is_empty());
        let bucket_only = |k: &str| (k == "LAKE_S3_BUCKET").then(|| "lake".to_string());
        assert!(hybrid_violations(&bucket_only).is_empty());
        let leaky = |k: &str| {
            matches!(k, "LAKE_STS_SECRET_KEY" | "LAKE_S3_ENDPOINT").then(|| "x".to_string())
        };
        assert_eq!(
            hybrid_violations(&leaky),
            vec!["LAKE_S3_ENDPOINT", "LAKE_STS_SECRET_KEY"]
        );
        let empty = |_: &str| Some(String::new());
        assert!(hybrid_violations(&empty).is_empty());
    }
}
