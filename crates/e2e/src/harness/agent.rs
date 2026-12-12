//! `lake-agent` processes. Each dials the metastore's agent stream with its
//! own client certificate (CN = agent id) and runs release-built workers.
//! An agent of a customer data plane (every agent of a hybrid test binary,
//! and the hybrid accounts' agents of phase 5) also gets the storage
//! identities, the grant public key and a loopback catalog proxy on a free
//! port. Per-run identities (`keys::run_agent`) get certificates on demand.

use super::build::{Profile, binary, target_dir};
use super::env::Env;
use super::keys::{agent_cert_dir, pki, serving_secret_dir};
use super::metastore::{self, Mode, agent_listen};
use super::process::Watched;
use anyhow::Result;

/// The data plane's storage identities plus the grant key and proxy port.
fn hybrid_vars(env: &Env, public_key: &std::path::Path) -> Vec<(String, String)> {
    let mut vars = vec![
        ("LAKE_DEPLOYMENT_MODE".to_string(), "hybrid".to_string()),
        (
            "LAKE_GRANT_PUBLIC_KEY".to_string(),
            public_key.display().to_string(),
        ),
        // Any free loopback port: two agents may run side by side.
        ("LAKE_AGENT_CATALOG_PROXY".to_string(), "0".to_string()),
    ];
    for key in [
        "LAKE_S3_REGION",
        "LAKE_S3_BUCKET",
        "LAKE_S3_ACCESS_KEY",
        "LAKE_S3_SECRET_KEY",
        "LAKE_STS_ENDPOINT",
        "LAKE_STS_ACCESS_KEY",
        "LAKE_STS_SECRET_KEY",
        "LAKE_STS_ROLE_ARN",
    ] {
        if let Some(value) = env.opt(key) {
            vars.push((key.to_string(), value));
        }
    }
    vars.push(("LAKE_S3_ENDPOINT".to_string(), env.s3_endpoint()));
    vars
}

/// Where an agent dials: a metastore's HTTP base URL and its agent stream port.
#[derive(Clone, Debug)]
pub struct AgentTarget {
    pub metastore_url: String,
    pub agent_port: String,
}

impl AgentTarget {
    /// The metastore of this test binary.
    pub fn e2e() -> Result<Self> {
        let env = Env::load();
        let port = agent_listen(&env)
            .rsplit(':')
            .next()
            .unwrap_or("8491")
            .to_string();
        Ok(Self {
            metastore_url: metastore::url()?,
            agent_port: port,
        })
    }
}

/// The kind of data plane an agent belongs to (business-spec
/// tenancy.data_planes). A customer plane's agent runs the hybrid way: it
/// holds the storage identities and turns signed grants into credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    Managed,
    Customer,
}

/// One agent to start: its identity (certificate CN), plane and metastore.
#[derive(Clone, Debug)]
pub struct AgentSpec {
    pub id: String,
    pub plane: Plane,
    pub target: AgentTarget,
    /// Extra environment (e.g. LAKE_AGENT_TEST_FAULT).
    pub extra: Vec<(String, String)>,
}

impl AgentSpec {
    /// Agent `id` of this test binary's metastore, in the binary's mode.
    pub fn e2e(id: &str) -> Result<Self> {
        let plane = match metastore::mode() {
            Mode::Hybrid => Plane::Customer,
            Mode::Saas => Plane::Managed,
        };
        Ok(Self {
            id: id.to_string(),
            plane,
            target: AgentTarget::e2e()?,
            extra: Vec::new(),
        })
    }

    /// Agent `id` of a customer data plane on this binary's metastore.
    pub fn customer(id: &str) -> Result<Self> {
        Ok(Self {
            plane: Plane::Customer,
            ..Self::e2e(id)?
        })
    }
}

pub struct AgentProcess {
    pub id: String,
    process: Watched,
}

impl AgentProcess {
    /// Starts agent `id` (`agent-1`, `agent-2`: certificates in dev/pki).
    pub fn start(id: &str) -> Result<Self> {
        Self::start_with(id, &[])
    }

    /// Like `start`, with extra environment (e.g. LAKE_AGENT_TEST_FAULT).
    pub fn start_with(id: &str, extra: &[(&str, &str)]) -> Result<Self> {
        let mut spec = AgentSpec::e2e(id)?;
        spec.extra = extra
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Self::launch(&spec)
    }

    /// Starts the agent `spec` describes; its certificate comes from the
    /// dev CA (`keys::agent_cert_dir`).
    pub fn launch(spec: &AgentSpec) -> Result<Self> {
        let env = Env::load();
        let pki = pki()?;
        let certs = agent_cert_dir(&spec.id)?;
        let bin = binary("lake-agent", "lake-agent", "LAKE_AGENT_BIN", Profile::Test)?;
        let worker = binary(
            "lake-worker",
            "lake-worker",
            "LAKE_WORKER_BIN",
            Profile::Release,
        )?;
        let target = target_dir()?;
        let id = &spec.id;
        let path = |p: std::path::PathBuf| p.display().to_string();
        let vars = [
            (
                "LAKE_CONTROL_URL",
                format!("https://localhost:{}", spec.target.agent_port),
            ),
            ("LAKE_AGENT_TLS_CA", path(pki.file("ca.pem"))),
            ("LAKE_AGENT_TLS_CERT", path(certs.join(format!("{id}.pem")))),
            (
                "LAKE_AGENT_TLS_KEY",
                path(certs.join(format!("{id}-key.pem"))),
            ),
            ("LAKE_METASTORE_URL", spec.target.metastore_url.clone()),
            ("LAKE_WORKER_BIN", path(worker)),
            (
                "LAKE_AGENT_WORK_DIR",
                path(target.join(format!("e2e-{id}-work"))),
            ),
            ("LAKE_CLICKHOUSE_URL", env.clickhouse_url()),
            ("LAKE_CLICKHOUSE_USER", env.clickhouse_user()),
            ("LAKE_CLICKHOUSE_PASSWORD", env.clickhouse_password()?),
            ("LAKE_SERVING_SECRET_DIR", path(serving_secret_dir()?)),
            ("RUST_LOG", env.or("RUST_LOG", "info")),
        ];
        let mut vars: Vec<(String, String)> =
            vars.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        for key in ["LAKE_OLTP_PORT", "LAKE_OLTP_PASSWORD"] {
            if let Some(value) = env.opt(key) {
                vars.push((key.to_string(), value));
            }
        }
        if spec.plane == Plane::Customer {
            vars.extend(hybrid_vars(&env, &pki.file("grant-public-key.pem")));
        }
        // The main plane's logs and AI gateway; a hybrid plane's or the
        // byoc deployment's agents override them through `extra`.
        let main = super::gateway::main_dirs()?;
        let ai = format!("http://{}", super::gateway::ai_listen(&env));
        vars.extend(main.agent_vars(&ai));
        vars.extend(spec.extra.iter().cloned());
        let log = target.join(format!("lake-agent-{id}-e2e.log"));
        Ok(Self {
            id: id.clone(),
            process: Watched::spawn(&bin, &log, &vars)?,
        })
    }

    pub fn pid(&self) -> Result<u32> {
        self.process.pid()
    }

    /// SIGKILL: the agent and its workers stop without a word to the control plane.
    pub fn kill(&mut self) {
        self.process.kill();
    }

    pub fn log(&self) -> String {
        self.process.log_text()
    }
}
