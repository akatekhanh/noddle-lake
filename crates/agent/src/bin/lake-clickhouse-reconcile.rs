//! lake-clickhouse-reconcile: brings the serving engine's access setup up to
//! date (ADR-041 default). An explicit operator step; the agent never does
//! this at start.
//!
//!   --users    create or update the split DDL and loader users
//!              (LAKE_CLICKHOUSE_DDL_* / LAKE_CLICKHOUSE_LOADER_*) as the
//!              admin (LAKE_CLICKHOUSE_USER / LAKE_CLICKHOUSE_PASSWORD)
//!   --readers  put the reader profile on the configured limits
//!              (LAKE_CLICKHOUSE_READER_*) and move every workspace reader
//!              onto it and LAKE_CLICKHOUSE_READER_HOSTS
//!
//! Without a flag it does both, users first. Reads the same environment as
//! lake-agent; prints user names and counts, never a password.

use lake_agent::adapters::clickhouse::ClickHouse;
use lake_agent::adapters::secrets::ReaderPasswords;
use lake_agent::config::ClickHouseConfig;

const USAGE: &str = "usage: lake-clickhouse-reconcile [--users] [--readers]";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let flags: Vec<String> = std::env::args().skip(1).collect();
    if let Some(unknown) = flags
        .iter()
        .find(|f| !matches!(f.as_str(), "--users" | "--readers"))
    {
        anyhow::bail!("unknown argument {unknown}\n{USAGE}");
    }
    let all = flags.is_empty();
    let users = all || flags.iter().any(|f| f == "--users");
    let readers = all || flags.iter().any(|f| f == "--readers");
    let config = ClickHouseConfig::from_env(&|k| std::env::var(k).ok())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    // Reconcile never creates or reads a reader password.
    let serving = ClickHouse::new(http, config, ReaderPasswords::new(".".into()));
    if users {
        let done = serving
            .reconcile_users()
            .await
            .map_err(anyhow::Error::msg)?;
        if done.is_empty() {
            println!("users: no split users configured (the agent uses the admin)");
        } else {
            println!("users: {} up to date", done.join(", "));
        }
    }
    if readers {
        let moved = serving
            .reconcile_readers()
            .await
            .map_err(anyhow::Error::msg)?;
        println!("readers: profile updated, {moved} reader(s) on it");
    }
    Ok(())
}
