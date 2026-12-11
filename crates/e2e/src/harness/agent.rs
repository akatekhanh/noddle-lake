//! `lake-agent` processes. Each dials the metastore's agent stream with its
//! own client certificate (CN = agent id) and runs release-built workers.

use super::build::{Profile, binary, target_dir};
use super::env::Env;
use super::keys::{pki, serving_secret_dir};
use super::metastore::{self, agent_listen};
use super::process::Watched;
use anyhow::Result;

pub struct AgentProcess {
    pub id: String,
    process: Watched,
}

impl AgentProcess {
    /// Starts agent `id` (`agent-1`, `agent-2`: certificates in dev/pki).
    pub fn start(id: &str) -> Result<Self> {
        let env = Env::load();
        let pki = pki()?;
        let bin = binary("lake-agent", "lake-agent", "LAKE_AGENT_BIN", Profile::Test)?;
        let worker = binary(
            "lake-worker",
            "lake-worker",
            "LAKE_WORKER_BIN",
            Profile::Release,
        )?;
        let target = target_dir()?;
        let port = agent_listen(&env)
            .rsplit(':')
            .next()
            .unwrap_or("8491")
            .to_string();
        let path = |p: std::path::PathBuf| p.display().to_string();
        let vars = [
            ("LAKE_CONTROL_URL", format!("https://localhost:{port}")),
            ("LAKE_AGENT_TLS_CA", path(pki.file("ca.pem"))),
            ("LAKE_AGENT_TLS_CERT", path(pki.file(&format!("{id}.pem")))),
            (
                "LAKE_AGENT_TLS_KEY",
                path(pki.file(&format!("{id}-key.pem"))),
            ),
            ("LAKE_METASTORE_URL", metastore::url()?),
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
        let vars: Vec<(String, String)> =
            vars.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let log = target.join(format!("lake-agent-{id}-e2e.log"));
        Ok(Self {
            id: id.to_string(),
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
