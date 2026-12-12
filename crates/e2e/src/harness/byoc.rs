//! A byoc dedicated deployment (business-spec tenancy.modes byoc, AC-TEN-06):
//! a second `lake-metastore` with LAKE_DEPLOYMENT_MODE=byoc, its own
//! database (`metastore_byoc_e2e`), its own agent stream and one account,
//! made on the e2e metastore (the platform plane) by createAccount. It
//! pulls that account's record from the platform every PULL_SECS with the
//! deployment token, which the harness writes to a 0600 file under the
//! target dir (never env or argv), and pushes its reports.
//!
//! Ports (127.0.0.1), next to the e2e ones (8481 / 8491 / 8486) and clear of
//! the dev byoc deployment (8580 / 8590 / 8585):
//!   LAKE_E2E_BYOC_PORT          8581  metastore HTTP
//!   LAKE_E2E_BYOC_AGENT_PORT    8591  agent stream (gRPC + mTLS)
//!   LAKE_E2E_BYOC_GATEWAY_PORT  8586  query gateway (LAKE_GATEWAY_URL),
//!                                     started by `Deployment::gateways`
//!   LAKE_E2E_BYOC_AI_GATEWAY_PORT 8588 AI gateway (LAKE_AI_GATEWAY_URL)
//!
//! The deployment's data plane keeps its logs and secret store under
//! `<target>/e2e-plane-byoc` (`plane::PlaneDirs`).
//!
//! One deployment per test binary, started on first use and stopped by its
//! watchdog when the test process exits. Each run makes a new byoc account;
//! the database keeps the earlier ones' rows, which the deployment ignores
//! (it serves only LAKE_DEPLOYMENT_ACCOUNT_ID).

use super::Stack;
use super::agent::{AgentProcess, AgentSpec, AgentTarget, Plane};
use super::build::{Profile, binary, target_dir};
use super::database::{self, run_blocking};
use super::env::Env;
use super::keys::{self, run_agent};
use super::metastore::{self, LEASE_SECS, STORAGE_VARS};
use super::plane::{GatewaySpec, PlaneDirs, start_gateways};
use super::process::{Watched, wait_for_port};
use super::tenancy::{FIRST_ADMIN, Tenant};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// LAKE_PLATFORM_PULL_SECS of the deployment under test.
pub const PULL_SECS: u64 = 2;
/// Long enough for a change on the platform to reach the deployment: a few
/// pulls plus slack for a slow machine.
pub const PULL_WAIT: Duration = Duration::from_secs(PULL_SECS * 5 + 20);

fn port(env: &Env, key: &str, default: &str) -> u16 {
    env.or(key, default).parse().unwrap_or(0)
}

/// Ports of the deployment: (metastore, agent stream, gateway).
pub fn ports(env: &Env) -> (u16, u16, u16) {
    (
        port(env, "LAKE_E2E_BYOC_PORT", "8581"),
        port(env, "LAKE_E2E_BYOC_AGENT_PORT", "8591"),
        port(env, "LAKE_E2E_BYOC_GATEWAY_PORT", "8586"),
    )
}

/// Port of the deployment's AI gateway.
pub fn ai_port(env: &Env) -> u16 {
    port(env, "LAKE_E2E_BYOC_AI_GATEWAY_PORT", "8588")
}

fn ai_url(env: &Env) -> String {
    format!("http://127.0.0.1:{}", ai_port(env))
}

/// The running deployment and its account.
pub struct Deployment {
    /// Base URL of the deployment's metastore.
    pub base: String,
    /// The account as the platform knows it (calls go to the platform).
    pub account: Tenant,
    /// The same account served by the deployment.
    pub tenant: Tenant,
    /// Identity of the deployment's agent (its managed data plane).
    pub agent_id: String,
    pub pid: u32,
    pub token_file: PathBuf,
    pub log: PathBuf,
}

impl Deployment {
    /// Starts the deployment's agent (one at a time: one identity), with
    /// the deployment's data-plane logs and AI gateway.
    pub fn agent(&self) -> Result<AgentProcess> {
        let env = Env::load();
        let spec = AgentSpec {
            id: self.agent_id.clone(),
            plane: Plane::Managed,
            target: AgentTarget {
                metastore_url: self.base.clone(),
                agent_port: ports(&env).1.to_string(),
            },
            extra: PlaneDirs::new("byoc")?.agent_vars(&ai_url(&env)),
        };
        AgentProcess::launch(&spec)
    }

    /// The deployment's data-plane directories.
    pub fn dirs(&self) -> Result<PlaneDirs> {
        PlaneDirs::new("byoc")
    }

    /// The deployment's query and AI gateways (started on first call, kept
    /// for the life of the test process): they serve only its account.
    pub fn gateways(&self) -> Result<(String, String)> {
        static STARTED: OnceLock<Result<(String, String), String>> = OnceLock::new();
        STARTED
            .get_or_init(|| self.start_gateways().map_err(|e| format!("{e:#}")))
            .clone()
            .map_err(anyhow::Error::msg)
    }

    fn start_gateways(&self) -> Result<(String, String)> {
        let env = Env::load();
        let spec = GatewaySpec {
            label: "byoc".into(),
            dirs: self.dirs()?,
            metastore_url: self.base.clone(),
            account_id: Some(self.tenant.id.clone()),
            bootstrap_store: None,
            catalog_url: None,
            query_port: ports(&env).2,
            ai_port: ai_port(&env),
        };
        Ok(start_gateways(&spec)?.forever())
    }

    /// The deployment token createAccount returned (shown once).
    pub fn token(&self) -> Result<String> {
        let token = self.account.created["deployment_token"].as_str();
        Ok(token
            .context("no deployment_token in createAccount")?
            .to_string())
    }

    pub fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

/// The byoc deployment of this test binary (started on first call).
pub fn deployment() -> Result<&'static Deployment> {
    static DEPLOYMENT: OnceLock<Result<Deployment, String>> = OnceLock::new();
    DEPLOYMENT
        .get_or_init(|| start().map_err(|e| format!("{e:#}")))
        .as_ref()
        .map_err(|e| anyhow::Error::msg(e.clone()))
}

fn start() -> Result<Deployment> {
    let account = run_blocking(|| async {
        let stack = Stack::up()?;
        let mut account = stack.create_account("byoc", None).await?;
        account.keep();
        Ok(account)
    })?;
    let token = account.created["deployment_token"]
        .as_str()
        .context("createAccount returned no deployment_token for a byoc account")?;
    let dir = target_dir()?.join("e2e-byoc");
    std::fs::create_dir_all(&dir)?;
    let token_file = dir.join("deployment-token");
    crate::pki::write_private(&token_file, token)?;
    let env = Env::load();
    let addr = format!("127.0.0.1:{}", ports(&env).0);
    wait_free(&addr)?;
    let agent_id = run_agent("byoc");
    let vars = process_vars(&env, &account, &agent_id, &token_file)?;
    let bin = binary(
        "lake-metastore",
        "lake-metastore",
        "LAKE_METASTORE_BIN",
        Profile::Test,
    )?;
    let log = target_dir()?.join("lake-metastore-byoc-e2e.log");
    let watched = Watched::spawn(&bin, &log, &vars)?;
    wait_for_port(&addr, Duration::from_secs(60), &log)?;
    let pid = watched.pid()?;
    // Lives as long as the test process; the watchdog stops it on exit.
    std::mem::forget(watched);
    let base = format!("http://{addr}");
    let tenant = account.on(&base);
    wait_account(&tenant, &log)?;
    Ok(Deployment {
        base,
        account,
        tenant,
        agent_id,
        pid,
        token_file,
        log,
    })
}

/// The previous test binary's deployment may still be stopping.
fn wait_free(addr: &str) -> Result<()> {
    let freed = Instant::now() + Duration::from_secs(5);
    while std::net::TcpStream::connect(addr).is_ok() && Instant::now() < freed {
        std::thread::sleep(Duration::from_millis(100));
    }
    if std::net::TcpStream::connect(addr).is_ok() {
        bail!("{addr} is busy; stop it or set LAKE_E2E_BYOC_PORT");
    }
    Ok(())
}

/// Waits until the deployment serves its account (first pull done).
fn wait_account(tenant: &Tenant, log: &std::path::Path) -> Result<()> {
    let admin = tenant.admin();
    run_blocking(move || async move {
        let deadline = Instant::now() + PULL_WAIT;
        loop {
            let (s, v) = admin.call("GET", "/1.0/lake/account", None, &[]).await?;
            if s == 200 {
                return Ok(());
            }
            if Instant::now() > deadline {
                bail!("the byoc deployment did not serve its account: HTTP {s} {v}");
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .with_context(|| format!("log: {}", log.display()))
}

/// Everything the byoc metastore reads; nothing about it is inherited.
fn process_vars(
    env: &Env,
    account: &Tenant,
    agent_id: &str,
    token_file: &std::path::Path,
) -> Result<Vec<(String, String)>> {
    let (http, agent, gateway) = ports(env);
    let pki = keys::pki()?;
    let keys = keys::keys();
    let path = |p: PathBuf| p.display().to_string();
    let mut vars: Vec<(String, String)> = [
        ("LAKE_DEPLOYMENT_MODE", "byoc".to_string()),
        ("LAKE_PLATFORM_URL", metastore::url()?),
        ("LAKE_DEPLOYMENT_ACCOUNT_ID", account.id.clone()),
        ("LAKE_DEPLOYMENT_TOKEN_FILE", path(token_file.to_path_buf())),
        ("LAKE_PLATFORM_PULL_SECS", PULL_SECS.to_string()),
        ("LAKE_ACCOUNT_NAME", account.name.clone()),
        ("LAKE_METASTORE_ADMINS", FIRST_ADMIN.to_string()),
        ("LAKE_ACCOUNT_ADMINS", FIRST_ADMIN.to_string()),
        ("LAKE_MANAGED_AGENTS", agent_id.to_string()),
        ("LAKE_DEV_AUTH", "1".to_string()),
        ("LAKE_LISTEN", format!("127.0.0.1:{http}")),
        (
            "LAKE_SYSTEM_EXPORT_INTERVAL_SECS",
            metastore::system_export_secs().to_string(),
        ),
        ("LAKE_AGENT_LISTEN", format!("127.0.0.1:{agent}")),
        ("LAKE_AGENT_SERVER_TLS_CA", path(pki.file("ca.pem"))),
        ("LAKE_AGENT_SERVER_TLS_CERT", path(pki.file("server.pem"))),
        (
            "LAKE_AGENT_SERVER_TLS_KEY",
            path(pki.file("server-key.pem")),
        ),
        ("LAKE_AGENT_LEASE_SECS", LEASE_SECS.to_string()),
        ("LAKE_TOKEN_KEY", keys.token_key.clone()),
        ("LAKE_DATA_TOKEN_KEY", keys.data_token_key.clone()),
        ("LAKE_GATEWAY_URL", format!("http://127.0.0.1:{gateway}")),
        ("LAKE_AI_GATEWAY_URL", ai_url(env)),
        ("LAKE_OPENFGA_URL", env.get("LAKE_OPENFGA_URL")?),
        ("RUST_LOG", env.or("RUST_LOG", "info")),
    ]
    .into_iter()
    .chain(database::service_env(env, &database::ensure_byoc(env)?)?)
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    for key in STORAGE_VARS {
        if let Some(v) = env.opt(key) {
            vars.push((key.to_string(), v));
        }
    }
    Ok(vars)
}
