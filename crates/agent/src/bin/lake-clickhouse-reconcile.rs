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
//!   --orphans --live-workspaces FILE [--drop]
//!              list the workspace databases (ws_<hex>) and readers
//!              (ws_<hex>_ro) whose workspace is not in FILE - one
//!              workspace uuid per line, from every metastore database
//!              sharing this ClickHouse - and, only with --drop, drop them
//!              with their staging tables. A dry run without --drop. The
//!              drop is refused when FILE is empty or matches no database.
//!
//! Without a flag it does --users and --readers, users first. Reads the same
//! environment as lake-agent; prints user and database names and counts,
//! never a password.

use std::collections::BTreeSet;

use anyhow::{Context, bail};
use lake_agent::adapters::clickhouse::ClickHouse;
use lake_agent::adapters::secrets::ReaderPasswords;
use lake_agent::config::ClickHouseConfig;
use uuid::Uuid;

const USAGE: &str = "usage: lake-clickhouse-reconcile [--users] [--readers]\n       \
     lake-clickhouse-reconcile --orphans --live-workspaces FILE [--drop]";

#[derive(Default)]
struct Args {
    users: bool,
    readers: bool,
    orphans: bool,
    live: Option<String>,
    drop: bool,
}

fn args(raw: &[String]) -> anyhow::Result<Args> {
    let mut a = Args::default();
    let mut it = raw.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--users" => a.users = true,
            "--readers" => a.readers = true,
            "--orphans" => a.orphans = true,
            "--drop" => a.drop = true,
            "--live-workspaces" => {
                a.live = Some(it.next().context("--live-workspaces needs a file")?.clone())
            }
            other => bail!("unknown argument {other}\n{USAGE}"),
        }
    }
    if a.orphans && (a.users || a.readers) {
        bail!("--orphans runs on its own\n{USAGE}");
    }
    if (a.drop || a.live.is_some()) && !a.orphans {
        bail!("--drop and --live-workspaces go with --orphans\n{USAGE}");
    }
    if !a.orphans && !a.users && !a.readers {
        (a.users, a.readers) = (true, true);
    }
    Ok(a)
}

/// One uuid per line; blank lines are skipped and anything else is an error.
fn live_workspaces(path: &str) -> anyhow::Result<BTreeSet<Uuid>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let mut live = BTreeSet::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let id = Uuid::parse_str(line)
            .with_context(|| format!("{path} line {}: not a workspace uuid", n + 1))?;
        live.insert(id);
    }
    Ok(live)
}

async fn orphans(serving: &ClickHouse, a: &Args) -> anyhow::Result<()> {
    let path = a
        .live
        .as_deref()
        .context("--orphans needs --live-workspaces FILE")?;
    let live = live_workspaces(path)?;
    let found = serving
        .orphan_sweep(&live)
        .await
        .map_err(anyhow::Error::msg)?;
    for o in &found.orphans {
        let has = |yes: bool| if yes { "present" } else { "gone" };
        println!(
            "orphan: {} (database {}, reader {} {})",
            o.names.database,
            has(o.has_database),
            o.names.reader,
            has(o.has_reader)
        );
    }
    println!(
        "orphans: {} workspace(s) without a live workspace, {} kept ({} live ids read)",
        found.orphans.len(),
        found.kept,
        live.len()
    );
    if !a.drop {
        println!("dry run: nothing dropped (add --drop to drop them)");
        return Ok(());
    }
    if let Some(why) = found.drop_refusal(&live) {
        bail!("refusing to drop: {why}");
    }
    let dropped = serving
        .drop_orphans(&found)
        .await
        .map_err(anyhow::Error::msg)?;
    println!("dropped: {dropped} workspace database(s) with their readers and staging tables");
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let a = args(&raw)?;
    let config = ClickHouseConfig::from_env(&|k| std::env::var(k).ok())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    // Reconcile never creates or reads a reader password.
    let serving = ClickHouse::new(http, config, ReaderPasswords::new(".".into()));
    if a.orphans {
        return orphans(&serving, &a).await;
    }
    if a.users {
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
    if a.readers {
        let moved = serving
            .reconcile_readers()
            .await
            .map_err(anyhow::Error::msg)?;
        println!("readers: profile updated, {moved} reader(s) on it");
    }
    Ok(())
}
