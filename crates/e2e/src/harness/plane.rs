//! A data plane's own services for phases 8-10 (architecture components
//! query_gateway, ai_gateway): the query gateway (warehouse statements,
//! database credentials, secrets) and the AI gateway (serving endpoints,
//! vector search). Both open the plane's secret store (same directory and
//! key file, as dev/lib/procs.sh); the plane's agents share the statement
//! log (exported to system.query.history) and the AI payload log with them.
//!
//! Every directory lives under the test target dir
//! (`e2e-plane-<name>/`), never under the repo's `.local/`. The secret
//! store's key is random per directory, written 0600, never printed.

use super::build::{Profile, binary, target_dir};
use super::env::Env;
use super::keys::{keys, serving_secret_dir};
use super::process::{Watched, wait_for_port};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::time::Duration;

/// A free loopback port (bound and released; good enough for one run).
pub fn free_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").context("bind a free port")?;
    Ok(listener.local_addr()?.port())
}

/// The directories one data plane's services share.
#[derive(Clone, Debug)]
pub struct PlaneDirs {
    pub root: PathBuf,
}

impl PlaneDirs {
    /// `<target>/e2e-plane-<name>`, created with its secret-store key.
    pub fn new(name: &str) -> Result<Self> {
        let dirs = Self {
            root: target_dir()?.join(format!("e2e-plane-{name}")),
        };
        for dir in [
            dirs.history(),
            dirs.payloads(),
            dirs.secrets(),
            dirs.backups(),
        ] {
            std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        }
        if !dirs.secret_key().exists() {
            let key = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            crate::pki::write_private(&dirs.secret_key(), &key)?;
        }
        Ok(dirs)
    }

    /// The gateway's statement log (M2), read by the plane's agents.
    pub fn history(&self) -> PathBuf {
        self.root.join("history")
    }

    /// The AI gateway's payload log, read by the plane's agents.
    pub fn payloads(&self) -> PathBuf {
        self.root.join("ai-payloads")
    }

    /// The plane's secret store (encrypted values).
    pub fn secrets(&self) -> PathBuf {
        self.root.join("secrets")
    }

    pub fn secret_key(&self) -> PathBuf {
        self.root.join("secret-store.key")
    }

    /// Database backups of a plane without a bucket of its own.
    pub fn backups(&self) -> PathBuf {
        self.root.join("oltp-backups")
    }

    fn scratch(&self, which: &str) -> PathBuf {
        self.root.join(format!("{which}-scratch"))
    }

    /// What an agent of this plane gets on top of the harness's settings.
    pub fn agent_vars(&self, ai_gateway_url: &str) -> Vec<(String, String)> {
        let path = |p: PathBuf| p.display().to_string();
        vec![
            ("LAKE_GATEWAY_HISTORY_DIR".into(), path(self.history())),
            ("LAKE_AI_GATEWAY_PAYLOAD_DIR".into(), path(self.payloads())),
            ("LAKE_AI_GATEWAY_URL".into(), ai_gateway_url.to_string()),
            ("LAKE_OLTP_BACKUP_DIR".into(), path(self.backups())),
            // stream_ingest reads connection secrets (ADR-031).
            ("LAKE_SECRET_STORE_DIR".into(), path(self.secrets())),
            ("LAKE_SECRET_STORE_KEY_FILE".into(), path(self.secret_key())),
        ]
    }

    /// Every file of the plane's statement and payload logs, as text.
    pub fn logged_text(&self) -> String {
        let mut text = String::new();
        for dir in [self.history(), self.payloads()] {
            collect_text(&dir, &mut text);
        }
        text
    }
}

fn collect_text(dir: &std::path::Path, out: &mut String) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_text(&path, out);
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.push_str(&String::from_utf8_lossy(&bytes));
            out.push('\n');
        }
    }
}

/// Where a plane's gateways run and whom they serve.
#[derive(Clone, Debug)]
pub struct GatewaySpec {
    /// Log and pid file names: `lake-<kind>-<label>-e2e.log`.
    pub label: String,
    pub dirs: PlaneDirs,
    /// The metastore serving the plane's accounts.
    pub metastore_url: String,
    /// LAKE_GATEWAY_ACCOUNT_ID: the one account served (hybrid, byoc).
    pub account_id: Option<String>,
    /// LAKE_OPENFGA_STORE for tokens without account claims (main plane).
    pub bootstrap_store: Option<String>,
    /// Iceberg REST the engines attach (a hybrid plane's catalog proxy);
    /// None = the metastore's.
    pub catalog_url: Option<String>,
    pub query_port: u16,
    pub ai_port: u16,
}

/// A plane's running gateways; both stop when this is dropped.
pub struct PlaneGateways {
    pub query: String,
    pub ai: String,
    processes: Vec<Watched>,
}

impl PlaneGateways {
    /// Keeps both processes for the life of the test process (their
    /// watchdogs stop them when it exits).
    pub fn forever(mut self) -> (String, String) {
        for p in self.processes.drain(..) {
            std::mem::forget(p);
        }
        (self.query.clone(), self.ai.clone())
    }
}

/// Settings both gateways read.
fn shared_vars(spec: &GatewaySpec, env: &Env) -> Result<Vec<(String, String)>> {
    let path = |p: PathBuf| p.display().to_string();
    let mut vars = vec![
        (
            "LAKE_DATA_TOKEN_KEY".to_string(),
            keys().data_token_key.clone(),
        ),
        ("LAKE_OPENFGA_URL".into(), env.get("LAKE_OPENFGA_URL")?),
        ("LAKE_METASTORE_URL".into(), spec.metastore_url.clone()),
        ("LAKE_SECRET_STORE_DIR".into(), path(spec.dirs.secrets())),
        (
            "LAKE_SECRET_STORE_KEY_FILE".into(),
            path(spec.dirs.secret_key()),
        ),
        ("RUST_LOG".into(), env.or("RUST_LOG", "info")),
    ];
    if let Some(store) = &spec.bootstrap_store {
        vars.push(("LAKE_OPENFGA_STORE".into(), store.clone()));
    }
    if let Some(account) = &spec.account_id {
        vars.push(("LAKE_GATEWAY_ACCOUNT_ID".into(), account.clone()));
    }
    if let Some(dir) = env.opt("LAKE_WORKER_EXTENSION_DIR") {
        vars.push(("LAKE_WORKER_EXTENSION_DIR".into(), dir));
    }
    Ok(vars)
}

fn query_vars(spec: &GatewaySpec, env: &Env) -> Result<Vec<(String, String)>> {
    let path = |p: PathBuf| p.display().to_string();
    let mut vars = shared_vars(spec, env)?;
    vars.extend([
        (
            "LAKE_GATEWAY_LISTEN".to_string(),
            format!("127.0.0.1:{}", spec.query_port),
        ),
        ("LAKE_CLICKHOUSE_URL".into(), env.clickhouse_url()),
        (
            "LAKE_SERVING_SECRET_DIR".into(),
            path(serving_secret_dir()?),
        ),
        ("LAKE_GATEWAY_HISTORY_DIR".into(), path(spec.dirs.history())),
        (
            "LAKE_GATEWAY_SCRATCH_DIR".into(),
            path(spec.dirs.scratch("gateway")),
        ),
        // Deleted scopes' values go quickly in tests.
        ("LAKE_SECRET_SWEEP_SECS".into(), "5".into()),
        // AI functions in warehouse statements call this plane's AI gateway.
        (
            "LAKE_GATEWAY_AI_URL".into(),
            format!("http://127.0.0.1:{}", spec.ai_port),
        ),
    ]);
    // Database credentials: the operational Postgres the agents use.
    for key in ["LAKE_OLTP_PORT", "LAKE_OLTP_PASSWORD"] {
        if let Some(value) = env.opt(key) {
            vars.push((key.to_string(), value));
        }
    }
    if let Some(url) = &spec.catalog_url {
        vars.push(("LAKE_GATEWAY_CATALOG_URL".into(), url.clone()));
    }
    Ok(vars)
}

fn ai_vars(spec: &GatewaySpec, env: &Env) -> Result<Vec<(String, String)>> {
    let path = |p: PathBuf| p.display().to_string();
    let mut vars = shared_vars(spec, env)?;
    vars.extend([
        (
            "LAKE_AI_GATEWAY_LISTEN".to_string(),
            format!("127.0.0.1:{}", spec.ai_port),
        ),
        (
            "LAKE_AI_GATEWAY_PAYLOAD_DIR".into(),
            path(spec.dirs.payloads()),
        ),
        (
            "LAKE_AI_GATEWAY_SCRATCH_DIR".into(),
            path(spec.dirs.scratch("ai")),
        ),
    ]);
    if let Some(url) = &spec.catalog_url {
        vars.push(("LAKE_AI_GATEWAY_CATALOG_URL".into(), url.clone()));
    }
    Ok(vars)
}

/// Starts the query gateway and the AI gateway `spec` describes.
pub fn start_gateways(spec: &GatewaySpec) -> Result<PlaneGateways> {
    let env = Env::load();
    let target = target_dir()?;
    let query_bin = binary(
        "lake-query-gateway",
        "lake-query-gateway",
        "LAKE_GATEWAY_BIN",
        Profile::Test,
    )?;
    let ai_bin = binary(
        "lake-ai-gateway",
        "lake-ai-gateway",
        "LAKE_AI_GATEWAY_BIN",
        Profile::Test,
    )?;
    let query_log = target.join(format!("lake-query-gateway-{}-e2e.log", spec.label));
    let ai_log = target.join(format!("lake-ai-gateway-{}-e2e.log", spec.label));
    let query = Watched::spawn(&query_bin, &query_log, &query_vars(spec, &env)?)?;
    let ai = Watched::spawn(&ai_bin, &ai_log, &ai_vars(spec, &env)?)?;
    let query_addr = format!("127.0.0.1:{}", spec.query_port);
    let ai_addr = format!("127.0.0.1:{}", spec.ai_port);
    wait_for_port(&query_addr, Duration::from_secs(30), &query_log)?;
    wait_for_port(&ai_addr, Duration::from_secs(30), &ai_log)?;
    Ok(PlaneGateways {
        query: format!("http://{query_addr}"),
        ai: format!("http://{ai_addr}"),
        processes: vec![query, ai],
    })
}
