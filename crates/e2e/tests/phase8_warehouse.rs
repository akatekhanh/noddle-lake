//! Phase-8 exit criteria (architecture rollout.phase_8): AC-WH-01 and
//! AC-INS-01 in saas, hybrid and byoc, through the real query gateway of
//! each mode's data plane, and daily operations of database instances.
//!
//! Per mode:
//! - warehouse: an analyst with CAN_USE runs executeStatement on a SQL
//!   warehouse (async: polled to its end); the rows come from the gateway;
//!   a table the analyst may not SELECT and a table whose row filter is not
//!   inert for the analyst are refused; a long statement is cancelled.
//! - history: the analyst sees its own entries; a CAN_USE holder does not
//!   see them, a CAN_MONITOR holder does; the control plane's entries and
//!   database never hold the statement text, while the data plane's
//!   statement log and system.query.history in its lake do.
//! - database instances: stop and start, capacity, a backup, and a
//!   short-lived credential from the gateway that an app logs in with.

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::data_plane::Gateway;
use lake_e2e::clients::lake::expect;
use lake_e2e::harness::leaks::ensure_absent;
use lake_e2e::harness::metastore::use_system_export;
use lake_e2e::harness::phase5::{text, wait_exported};
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::tenancy::FIRST_ADMIN;
use lake_e2e::harness::{Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use sqlx::Connection;
use std::time::{Duration, Instant};

const OWNER: &str = "e2e_wh_owner";
const ANALYST: &str = "e2e_wh_analyst";
const PEER: &str = "e2e_wh_peer";
const MONITOR: &str = "e2e_wh_monitor";
const ROW_WAIT: Duration = Duration::from_secs(600);

struct Tables {
    /// 3,000 rows: a three-way self join keeps a warehouse busy.
    big: String,
    readable: String,
    hidden: String,
    filtered: String,
}

/// Three tables of the owner; the analyst may SELECT two of them, one of
/// which has a row filter.
async fn tables(site: &Site, sb: &Sandbox) -> Result<Tables> {
    let mut names = Vec::new();
    for _ in 0..3 {
        let name = unique("t");
        let full = format!("lake.{}.{name}", sb.schema);
        site.sql_ok(
            OWNER,
            &sb.catalog,
            &format!("CREATE TABLE {full} (id INTEGER, region VARCHAR)"),
        )
        .await?;
        site.sql_ok(
            OWNER,
            &sb.catalog,
            &format!("INSERT INTO {full} VALUES (1, 'eu'), (2, 'us')"),
        )
        .await?;
        names.push(format!("{}.{}.{name}", sb.catalog, sb.schema));
    }
    let big = unique("big");
    let lake = format!("lake.{}.{big}", sb.schema);
    let sql = format!("CREATE TABLE {lake} AS SELECT range AS id FROM range(3000)");
    site.sql_ok(OWNER, &sb.catalog, &sql).await?;
    let big = format!("{}.{}.{big}", sb.catalog, sb.schema);
    let admin = site.tenant.admin();
    admin.grant("table", &big, ANALYST, &["SELECT"]).await?;
    admin
        .grant(
            "catalog",
            &sb.catalog,
            ANALYST,
            &["USE CATALOG", "USE SCHEMA"],
        )
        .await?;
    admin
        .grant("table", &names[0], ANALYST, &["SELECT"])
        .await?;
    admin
        .grant("table", &names[2], ANALYST, &["SELECT"])
        .await?;
    site.user(OWNER)
        .set_row_filter(&names[2], "region = 'eu'")
        .await?;
    Ok(Tables {
        big,
        readable: names[0].clone(),
        hidden: names[1].clone(),
        filtered: names[2].clone(),
    })
}

/// A refusal: HTTP 4xx, or a statement that failed with PERMISSION_DENIED.
fn refused(reply: &(u16, Value)) -> bool {
    let (s, v) = reply;
    if (400..500).contains(s) {
        return true;
    }
    v["status"] == json!("failed") && v.to_string().contains("PERMISSION_DENIED")
}

async fn final_of(gw: &Gateway, reply: (u16, Value)) -> Result<(u16, Value)> {
    if reply.0 != 200 || !matches!(reply.1["status"].as_str(), Some("pending" | "running")) {
        return Ok(reply);
    }
    let id = text(&reply.1, "statement_id")?.to_string();
    Ok((200, gw.wait_statement(&id, Duration::from_secs(180)).await?))
}

/// Statements of the analyst; returns the id of the readable query and the
/// marker its text carries.
async fn statements(site: &Site, wh: &str, t: &Tables) -> Result<(String, String)> {
    let gw = Gateway::new(&site.gateway, &site.data_token(ANALYST).await?);
    let marker = unique("textmarker");
    let sql = format!("SELECT id AS {marker} FROM {} ORDER BY id", t.readable);
    let done = gw.run(wh, &sql).await?;
    ensure!(done["status"] == json!("succeeded"), "{done}");
    ensure!(
        done["rows"] == json!([[1], [2]]),
        "rows from the gateway: {done}"
    );
    let id = text(&done, "statement_id")?.to_string();
    let (s, profile) = gw.profile(&id).await?;
    ensure!(s == 200 && profile["statement"] == json!(sql), "{profile}");

    let hidden = gw
        .execute(wh, &format!("SELECT * FROM {}", t.hidden), 30)
        .await?;
    let hidden = final_of(&gw, hidden).await?;
    ensure!(refused(&hidden), "no SELECT: {hidden:?}");
    let filtered = gw
        .execute(wh, &format!("SELECT * FROM {}", t.filtered), 30)
        .await?;
    let filtered = final_of(&gw, filtered).await?;
    ensure!(
        refused(&filtered),
        "a row filter not inert for the caller: {filtered:?}"
    );

    let b = &t.big;
    let long = format!("SELECT count(*) FROM {b} x, {b} y, {b} z WHERE x.id + y.id + z.id = 1");
    let (s, started) = gw.execute(wh, &long, 0).await?;
    ensure!(s == 200, "{started}");
    ensure!(
        matches!(started["status"].as_str(), Some("pending" | "running")),
        "asynchronous: {started}"
    );
    let long = text(&started, "statement_id")?.to_string();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (s, v) = gw.cancel(&long).await?;
    ensure!(s == 200, "cancelStatement: HTTP {s} {v}");
    let cancelled = gw.wait_statement(&long, Duration::from_secs(60)).await?;
    ensure!(cancelled["status"] == json!("cancelled"), "{cancelled}");

    let other = Gateway::new(&site.gateway, &site.data_token(PEER).await?);
    let (s, _) = other.statement(&id).await?;
    ensure!(s >= 400, "another principal reads no statement: HTTP {s}");
    Ok((id, marker))
}

/// Waits until `who` sees statement `id` with `query` (listQueryHistory).
async fn sees(site: &Site, who: &str, query: &str, id: &str) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let entries = site.user(who).query_history(query).await?;
        if let Some(e) = entries.iter().find(|e| e["statement_id"] == json!(id)) {
            return Ok(e.clone());
        }
        ensure!(
            Instant::now() < deadline,
            "{who} never saw {id}: {entries:?}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// AC-INS-01: who sees an entry, and where the text is (and is not).
async fn history(site: &Site, wh: &str, id: &str, marker: &str) -> Result<()> {
    let own = sees(site, ANALYST, &format!("principal={ANALYST}"), id).await?;
    ensure!(
        own["source"] == json!("sql_editor") || own["source"] == json!("api"),
        "{own}"
    );
    ensure!(own["statement_kind"] == json!("SELECT"), "{own}");
    ensure!(!own.to_string().contains(marker), "M1 only: {own}");
    let by_compute = format!("compute_id={wh}");
    sees(site, MONITOR, &by_compute, id).await?;
    let (s, peer) = site
        .user(PEER)
        .get(&format!("/1.0/lake/query-history?{by_compute}"))
        .await?;
    ensure!(
        s == 403 || !peer.to_string().contains(id),
        "CAN_USE sees only its own: HTTP {s} {peer}"
    );
    ensure_absent(&site.control_dbs, marker, "the statement text").await?;
    ensure!(
        site.dirs.logged_text().contains(marker),
        "the data plane's statement log has the text"
    );
    // system.query.history in the data plane's lake has it with its text
    // (the system catalog is owned by `system`: the admin reads by grant).
    let admin = site.admin();
    // The schema and table exist once the first export has run.
    wait_exported(&admin, &["query.history"], 0).await?;
    admin
        .grant("catalog", "system", FIRST_ADMIN, &["USE CATALOG"])
        .await?;
    admin
        .grant("schema", "system.query", FIRST_ADMIN, &["USE SCHEMA"])
        .await?;
    admin
        .grant("table", "system.query.history", FIRST_ADMIN, &["SELECT"])
        .await?;
    let sql = format!(
        "SELECT statement_id FROM lake.query.history \
         WHERE statement_id = '{id}' AND statement_text LIKE '%{marker}%'"
    );
    let deadline = Instant::now() + ROW_WAIT;
    loop {
        let job = site.sql_ok(FIRST_ADMIN, "system", &sql).await;
        if let Ok(j) = &job
            && j["result"]["row_counts"] == json!([1])
        {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "{id} not in system.query.history: {job:?}"
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

async fn warehouse(site: &Site) -> Result<()> {
    let sb = site.sandbox(OWNER, &[]).await?;
    let t = tables(site, &sb).await?;
    let owner = site.user(OWNER);
    let wh = expect(
        "createCompute",
        owner
            .create_compute(
                json!({ "name": unique("wh"), "engine": "duckdb", "kind": "sql_warehouse" }),
            )
            .await?,
        201,
    )?;
    let wh = text(&wh, "id")?.to_string();
    owner.grant_compute(&wh, ANALYST, "CAN_USE").await?;
    owner.grant_compute(&wh, PEER, "CAN_USE").await?;
    owner.grant_compute(&wh, MONITOR, "CAN_MONITOR").await?;
    let (id, marker) = statements(site, &wh, &t).await?;
    history(site, &wh, &id, &marker).await
}

/// Waits until the instance reaches `state`.
async fn instance_in(site: &Site, name: &str, state: &str) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let got = site.user(OWNER).get_instance(name).await?;
        if got["state"] == json!(state) {
            return Ok(got);
        }
        ensure!(Instant::now() < deadline, "instance never {state}: {got}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn set_state(site: &Site, name: &str, body: Value) -> Result<Value> {
    let path = format!("/1.0/lake/database-instances/{name}/state");
    expect(
        "setDatabaseInstanceState",
        site.user(OWNER).post(&path, body).await?,
        200,
    )
}

async fn database_instance(site: &Site) -> Result<()> {
    let owner = site.user(OWNER);
    let name = unique("db");
    owner.create_instance(&name).await?;
    instance_in(site, &name, "AVAILABLE").await?;
    set_state(site, &name, json!({ "state": "stopped" })).await?;
    instance_in(site, &name, "STOPPED").await?;
    let resized = set_state(
        site,
        &name,
        json!({ "state": "running", "capacity": "CU_2" }),
    )
    .await?;
    ensure!(resized["capacity"] == json!("CU_2"), "{resized}");
    instance_in(site, &name, "AVAILABLE").await?;
    backup(site, &name).await?;
    credential(site, &name).await
}

/// A backup of the instance succeeds.
async fn backup(site: &Site, name: &str) -> Result<()> {
    let owner = site.user(OWNER);
    let backups = format!("/1.0/lake/database-instances/{name}/backups");
    let backup = expect(
        "createDatabaseBackup",
        owner.post(&backups, json!({})).await?,
        200,
    )?;
    let backup_id = text(&backup, "backup_id")?.to_string();
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let list = owner.get_ok(&backups).await?;
        let mine = list["backups"].as_array().and_then(|b| {
            b.iter()
                .find(|x| x["backup_id"] == json!(backup_id))
                .cloned()
        });
        if mine
            .as_ref()
            .is_some_and(|b| b["state"] == json!("succeeded"))
        {
            break;
        }
        ensure!(Instant::now() < deadline, "backup never succeeded: {list}");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Ok(())
}

/// A short-lived credential from the gateway that an app logs in with;
/// none for a member without CAN_USE.
async fn credential(site: &Site, name: &str) -> Result<()> {
    let gw = Gateway::new(&site.gateway, &site.data_token(OWNER).await?);
    let (s, cred) = gw.database_credential(name).await?;
    ensure!(s == 200, "generateDatabaseCredential: HTTP {s} {cred}");
    // expires_at is epoch milliseconds, like the rest of the API.
    let expires_at = cred["expires_at"].as_i64().context("expires_at")?;
    let ttl = expires_at - chrono::Utc::now().timestamp_millis();
    ensure!(ttl > 0 && ttl <= 3_660_000, "short-lived: {ttl} ms");
    let port = u16::try_from(cred["port"].as_u64().context("port")?)?;
    let options = sqlx::postgres::PgConnectOptions::new()
        .host(text(&cred, "host")?)
        .port(port)
        .username(text(&cred, "username")?)
        .password(text(&cred, "password")?)
        .database(text(&cred, "database")?);
    let mut conn = sqlx::PgConnection::connect_with(&options)
        .await
        .context("an app logs in with the credential")?;
    let one: i32 = sqlx::query_scalar("SELECT 1").fetch_one(&mut conn).await?;
    ensure!(one == 1);
    let stranger = Gateway::new(&site.gateway, &site.data_token(PEER).await?);
    let (s, v) = stranger.database_credential(name).await?;
    ensure!(s == 403, "no CAN_USE on the instance: HTTP {s} {v}");
    Ok(())
}

async fn suite(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    use_system_export()?;
    let stack = Stack::up()?;
    let opts = SiteOptions {
        members: vec![OWNER.into(), ANALYST.into(), PEER.into(), MONITOR.into()],
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, mode, opts).await?;
    warehouse(&site).await?;
    database_instance(&site).await?;
    Ok(())
}

// covers("AC-WH-01")
// covers("AC-INS-01")
#[tokio::test]
async fn warehouse_queries_history_and_databases_in_saas() {
    suite(SiteMode::Saas).await.unwrap();
}

// covers("AC-WH-01")
// covers("AC-INS-01")
#[tokio::test]
async fn warehouse_queries_history_and_databases_in_hybrid() {
    suite(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-WH-01")
// covers("AC-INS-01")
#[tokio::test]
async fn warehouse_queries_history_and_databases_in_byoc() {
    suite(SiteMode::Byoc).await.unwrap();
}
