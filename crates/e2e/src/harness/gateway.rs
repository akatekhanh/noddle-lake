//! The query gateway under test: one per test binary, on LAKE_E2E_GATEWAY_PORT
//! (default 8486), sharing the data-token key with the metastore.

use super::build::{Profile, binary, target_dir};
use super::env::Env;
use super::keys::{keys, serving_secret_dir};
use super::metastore::{self, gateway_listen};
use super::process::{Watched, wait_for_port};
use anyhow::Result;
use std::sync::OnceLock;
use std::time::Duration;

/// Base URL of the gateway (started once per test binary).
pub fn url() -> Result<String> {
    static STARTED: OnceLock<Result<(String, u32), String>> = OnceLock::new();
    STARTED
        .get_or_init(|| start().map_err(|e| format!("{e:#}")))
        .clone()
        .map(|(url, _)| url)
        .map_err(anyhow::Error::msg)
}

fn start() -> Result<(String, u32)> {
    let env = Env::load();
    let addr = gateway_listen(&env);
    let bin = binary(
        "lake-query-gateway",
        "lake-query-gateway",
        "LAKE_GATEWAY_BIN",
        Profile::Test,
    )?;
    let log = target_dir()?.join("lake-query-gateway-e2e.log");
    let vars = vec![
        ("LAKE_GATEWAY_LISTEN".to_string(), addr.clone()),
        (
            "LAKE_DATA_TOKEN_KEY".to_string(),
            keys().data_token_key.clone(),
        ),
        ("LAKE_OPENFGA_URL".to_string(), env.get("LAKE_OPENFGA_URL")?),
        ("LAKE_METASTORE_URL".to_string(), metastore::url()?),
        ("LAKE_CLICKHOUSE_URL".to_string(), env.clickhouse_url()),
        (
            "LAKE_SERVING_SECRET_DIR".to_string(),
            serving_secret_dir()?.display().to_string(),
        ),
    ];
    let watched = Watched::spawn(&bin, &log, &vars)?;
    wait_for_port(&addr, Duration::from_secs(30), &log)?;
    let pid = watched.pid()?;
    // Lives as long as the test process; the watchdog stops it on exit.
    std::mem::forget(watched);
    Ok((format!("http://{addr}"), pid))
}
