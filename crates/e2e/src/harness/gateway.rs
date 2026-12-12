//! The main data plane's gateways under test, one pair per test binary,
//! sharing the data-token key with the metastore: the query gateway on
//! LAKE_E2E_GATEWAY_PORT (default 8486) and the AI gateway on
//! LAKE_E2E_AI_GATEWAY_PORT (default 8488), with the plane's secret store,
//! statement log and payload log under `<target>/e2e-plane-main`. They
//! serve every account of the e2e metastore whose workspaces run on the
//! managed plane (saas accounts); a hybrid account's plane and the byoc
//! deployment start their own (`plane`, `byoc`).

use super::env::Env;
use super::metastore::{self, gateway_listen};
use super::plane::{GatewaySpec, PlaneDirs, start_gateways};
use anyhow::Result;
use std::sync::OnceLock;

/// Where the main plane's AI gateway listens (the metastore hands it out
/// and the managed agents embed through it).
pub fn ai_listen(env: &Env) -> String {
    format!("127.0.0.1:{}", env.or("LAKE_E2E_AI_GATEWAY_PORT", "8488"))
}

/// The main plane's directories.
pub fn main_dirs() -> Result<PlaneDirs> {
    PlaneDirs::new("main")
}

fn port_of(addr: &str) -> u16 {
    addr.rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0)
}

/// Base URLs of both gateways (started once per test binary).
fn both() -> Result<(String, String)> {
    static STARTED: OnceLock<Result<(String, String), String>> = OnceLock::new();
    STARTED
        .get_or_init(|| start().map_err(|e| format!("{e:#}")))
        .clone()
        .map_err(anyhow::Error::msg)
}

/// Base URL of the query gateway.
pub fn url() -> Result<String> {
    Ok(both()?.0)
}

/// Base URL of the AI gateway.
pub fn ai_url() -> Result<String> {
    Ok(both()?.1)
}

fn start() -> Result<(String, String)> {
    let env = Env::load();
    let spec = GatewaySpec {
        label: "main".into(),
        dirs: main_dirs()?,
        metastore_url: metastore::url()?,
        account_id: None,
        // The bootstrap account's store, for data tokens that carry no
        // `fga_store` (as dev/lib/procs.sh). A byoc gateway never gets it.
        bootstrap_store: Some(env.or("LAKE_OPENFGA_STORE", "noddle-lake")),
        catalog_url: None,
        query_port: port_of(&gateway_listen(&env)),
        ai_port: port_of(&ai_listen(&env)),
    };
    Ok(start_gateways(&spec)?.forever())
}
