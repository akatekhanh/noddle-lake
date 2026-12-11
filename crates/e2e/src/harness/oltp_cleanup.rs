//! Change feeds leave a logical replication slot on the OLTP server until
//! their cleanup job drops it; the server holds only max_replication_slots.
//!
//! - `FeedCleanup`: deletes the feeds a test created when it goes out of
//!   scope, also when the test panics, and waits for each cleanup job.
//! - `sweep_stale_slots_once`: drops inactive `noddle_feed_*` slots that an
//!   earlier e2e run left behind. A slot is dropped only when its database
//!   belongs to an e2e instance, not to a dev instance, and neither metastore
//!   database has its feed, so a dev stack's slot is never touched.

use super::database::{self, run_blocking};
use super::env::Env;
use super::{AgentProcess, metastore};
use crate::clients::metastore::Api;
use crate::clients::oltp::oltp_options;
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use sqlx::{Connection, PgConnection};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

/// How long a cleanup job may take.
const CLEANUP_WAIT: Duration = Duration::from_secs(180);

/// The change feeds one test created; deleted when this goes out of scope.
/// Declare it before the test's agents: it is then dropped after them and
/// starts its own agent for the cleanup jobs.
pub struct FeedCleanup {
    owner: String,
    feeds: Mutex<Vec<String>>,
}

impl FeedCleanup {
    /// Feeds are deleted as `dev:<owner>`.
    pub fn new(owner: &str) -> Self {
        Self {
            owner: owner.to_string(),
            feeds: Mutex::new(Vec::new()),
        }
    }

    /// Delete feed `id` at the end of the test.
    pub fn track(&self, id: &str) {
        if let Ok(mut feeds) = self.feeds.lock() {
            feeds.push(id.to_string());
        }
    }
}

impl Drop for FeedCleanup {
    fn drop(&mut self) {
        let feeds = self.feeds.lock().map(|f| f.clone()).unwrap_or_default();
        if feeds.is_empty() {
            return;
        }
        let owner = self.owner.clone();
        let result = run_blocking(move || async move { delete_feeds(&owner, &feeds).await });
        match result {
            Ok(()) => {}
            Err(e) if std::thread::panicking() => eprintln!("change feed cleanup: {e:#}"),
            Err(e) => panic!("change feed cleanup: {e:#}"),
        }
    }
}

/// Deletes the feeds that still exist and waits for their cleanup jobs.
async fn delete_feeds(owner: &str, feeds: &[String]) -> Result<()> {
    let api = Api::new(&metastore::url()?, &format!("dev:{owner}"));
    let mut jobs = Vec::new();
    for id in feeds {
        // A test that deletes its feed itself leaves nothing to do here.
        if api.get_change_feed(id).await.is_err() {
            continue;
        }
        let gone = api
            .delete_oltp(&format!("/1.0/lake/change-feeds/{id}"))
            .await?;
        let job = gone["cleanup_job_id"].as_str().unwrap_or_default();
        jobs.push(job.to_string());
    }
    if jobs.is_empty() {
        return Ok(());
    }
    let _agent = AgentProcess::start("agent-1")?;
    for job in jobs {
        let done = api.wait_job_done(&job, CLEANUP_WAIT).await?;
        ensure!(done["status"] == json!("succeeded"), "cleanup job: {done}");
    }
    Ok(())
}

/// Feed slots and instance databases one metastore database records.
struct Records {
    slots: HashSet<String>,
    databases: HashSet<String>,
}

impl Records {
    /// Read-only; the connecting user owns the tables, so row-level
    /// security does not narrow the view to one workspace.
    async fn read(url: &str, label: &str) -> Result<Self> {
        let mut conn = PgConnection::connect(url)
            .await
            .with_context(|| format!("connect to the {label} metastore database"))?;
        sqlx::raw_sql("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY")
            .execute(&mut conn)
            .await?;
        let slots = "SELECT 'noddle_feed_' || replace(id::text, '-', '') FROM change_feeds";
        let databases = "SELECT 'db_' || replace(id::text, '-', '') FROM database_instances";
        Ok(Self {
            slots: column(&mut conn, slots).await?,
            databases: column(&mut conn, databases).await?,
        })
    }
}

async fn column(conn: &mut PgConnection, sql: &str) -> Result<HashSet<String>> {
    let rows: Vec<String> = sqlx::query_scalar(sql).fetch_all(conn).await?;
    Ok(rows.into_iter().collect())
}

/// Once per test binary: drops the stale e2e feed slots; returns their names.
pub async fn sweep_stale_slots_once(env: &Env) -> Result<Vec<String>> {
    static SWEPT: tokio::sync::OnceCell<Vec<String>> = tokio::sync::OnceCell::const_new();
    let swept = SWEPT.get_or_try_init(|| sweep_stale_slots(env)).await?;
    Ok(swept.clone())
}

async fn sweep_stale_slots(env: &Env) -> Result<Vec<String>> {
    metastore::url()?; // the e2e database exists and is migrated
    let e2e = Records::read(&database::url(env)?, "e2e").await?;
    let dev = Records::read(&env.get("LAKE_DATABASE_URL")?, "dev").await?;
    let mut server = PgConnection::connect_with(&oltp_options(env, "postgres")?).await?;
    let inactive: Vec<(String, String)> = sqlx::query_as(
        r"SELECT slot_name::text, database::text FROM pg_replication_slots
          WHERE NOT active AND slot_type = 'logical' AND slot_name LIKE 'noddle\_feed\_%'",
    )
    .fetch_all(&mut server)
    .await?;
    let mut dropped = Vec::new();
    for (slot, database) in inactive {
        let ours = e2e.databases.contains(&database) && !dev.databases.contains(&database);
        let orphaned = !e2e.slots.contains(&slot) && !dev.slots.contains(&slot);
        if ours && orphaned {
            drop_slot(env, &slot, &database).await?;
            dropped.push(slot);
        }
    }
    Ok(dropped)
}

/// Drops the slot and the publication of the same name in its database.
async fn drop_slot(env: &Env, slot: &str, database: &str) -> Result<()> {
    if !slot.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        bail!("unexpected slot name {slot:?}");
    }
    let mut conn = PgConnection::connect_with(&oltp_options(env, database)?).await?;
    sqlx::raw_sql(&format!("DROP PUBLICATION IF EXISTS {slot}"))
        .execute(&mut conn)
        .await?;
    sqlx::query("SELECT pg_drop_replication_slot($1)")
        .bind(slot)
        .execute(&mut conn)
        .await
        .with_context(|| format!("drop replication slot {slot}"))?;
    Ok(())
}
