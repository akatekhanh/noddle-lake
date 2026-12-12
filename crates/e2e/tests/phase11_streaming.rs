//! Streaming ingest exit criteria (ADR-031, business-spec streaming):
//! AC-STREAM-01 in saas, hybrid and byoc, against the dev stack's Redpanda
//! (dev/compose.yaml service redpanda).
//!
//! Per mode:
//! - a KAFKA connection to Redpanda's SASL/SCRAM listener: a secret option
//!   sent to the control plane is refused; the password goes through the
//!   plane's query gateway (putConnectionSecrets);
//! - a member without USE CONNECTION cannot submit a stream_ingest job;
//! - the owner's job creates the bronze table and appends every record of a
//!   two-partition topic; a second run appends nothing;
//! - after more records, two jobs race on the table: their commits retry
//!   on each other and the table still holds every record exactly once;
//! - the password is in no control-plane table, no connection answer and
//!   no job result.

mod support_stream;

use anyhow::{Result, ensure};
use lake_e2e::clients::data_plane::Gateway;
use lake_e2e::clients::lake::ok;
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::leaks::ensure_absent;
use lake_e2e::harness::phase5::{JOB_WAIT, text};
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::tenancy::FIRST_ADMIN;
use lake_e2e::harness::{Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use support_stream::Redpanda;

const OWNER: &str = "e2e_stream_owner";
const STRANGER: &str = "e2e_stream_stranger";
const UC: &str = "/2.1/unity-catalog";
const JOBS: &str = "/1.0/lake/jobs";
const PARTITIONS: i32 = 2;

struct Kafka {
    connection: String,
    password: String,
}

/// A KAFKA connection with SCRAM credentials; the password reaches only
/// the plane's secret store. The owner gets USE CONNECTION.
async fn connection(site: &Site, rp: &Redpanda) -> Result<Kafka> {
    let admin = site.admin();
    let (user, password) = rp.scram_user().await?;
    let name = unique("redpanda");
    let options = json!({
        "bootstrap_servers": rp.sasl_brokers,
        "security_protocol": "SASL_PLAINTEXT",
        "sasl_mechanism": "SCRAM-SHA-256",
        "username": user,
        "flavor": "redpanda",
    });
    let body = json!({ "name": name, "connection_type": "KAFKA", "options": options });
    ok(
        "createConnection",
        admin.post(&format!("{UC}/connections"), body).await?,
    )?;
    for (bad, why) in [
        (
            json!({ "bootstrap_servers": rp.sasl_brokers, "sasl_password": "inline" }),
            "a secret option",
        ),
        (
            json!({ "security_protocol": "PLAINTEXT" }),
            "no bootstrap_servers",
        ),
    ] {
        let body = json!({ "name": unique("bad"), "connection_type": "KAFKA", "options": bad });
        let (s, v) = admin.post(&format!("{UC}/connections"), body).await?;
        ensure!(s == 400, "{why}: HTTP {s} {v}");
    }
    let gw = Gateway::new(&site.gateway, &site.data_token(FIRST_ADMIN).await?);
    let (s, v) = gw
        .put_connection_secrets(&name, json!({ "sasl_password": password }))
        .await?;
    ensure!(
        (200..300).contains(&s),
        "putConnectionSecrets: HTTP {s} {v}"
    );
    admin
        .grant("connection", &name, OWNER, &["USE CONNECTION"])
        .await?;
    Ok(Kafka {
        connection: name,
        password,
    })
}

fn job_body(kafka: &Kafka, topic: &str, table: &str) -> Value {
    json!({
        "kind": "stream_ingest",
        "max_attempts": 3,
        "payload": {
            "connection": kafka.connection,
            "topics": [topic],
            "target_table": table,
            "format": "json",
            "max_records": 1000,
        },
    })
}

/// Submits a stream_ingest job as `api`; its id.
async fn submit(api: &Api, body: Value) -> Result<String> {
    let job = ok("submitJob", api.post(JOBS, body).await?)?;
    Ok(text(&job, "id")?.to_string())
}

/// Waits for job `id`; its result, once it succeeded.
async fn succeeded(api: &Api, id: &str) -> Result<Value> {
    let done = api.wait_job_done(id, JOB_WAIT).await?;
    ensure!(
        done["status"] == json!("succeeded"),
        "stream_ingest: {done}"
    );
    Ok(done["result"].clone())
}

/// Rows a SELECT returns, counted by the owner's sql job (only the count
/// leaves the data plane).
async fn rows(site: &Site, sb: &Sandbox, sql: &str) -> Result<u64> {
    let done = site.sql_ok(OWNER, &sb.catalog, sql).await?;
    done["result"]["row_counts"][0]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("no row count: {done}"))
}

/// The table holds `n` records, each (partition, offset) once.
async fn exactly(site: &Site, sb: &Sandbox, table: &str, n: u64) -> Result<()> {
    let all = rows(site, sb, &format!("SELECT \"_offset\" FROM {table}")).await?;
    ensure!(all == n, "{table} holds {all} rows, not {n}");
    let twice =
        format!("SELECT \"_partition\", \"_offset\" FROM {table} GROUP BY ALL HAVING count(*) > 1");
    ensure!(rows(site, sb, &twice).await? == 0, "a record landed twice");
    let decoded =
        format!("SELECT value FROM {table} WHERE value LIKE '{{\"n\":%' AND \"_key\" LIKE 'k%'");
    ensure!(rows(site, sb, &decoded).await? == n, "values kept as text");
    Ok(())
}

/// Runs the job and checks the table holds `total` records; the result.
async fn run(ctx: &Ctx<'_>, read: u64, total: u64) -> Result<Value> {
    let owner = ctx.site.user(OWNER);
    let done = succeeded(&owner, &submit(&owner, ctx.body.clone()).await?).await?;
    ensure!(
        done["records"] == json!(read),
        "expected {read} records: {done}"
    );
    exactly(ctx.site, ctx.sb, &ctx.lake, total).await?;
    Ok(done)
}

/// Two jobs started together over `new` fresh records: their commits
/// retry on each other and every record still lands once.
async fn race(ctx: &Ctx<'_>, new: u64, total: u64) -> Result<Vec<Value>> {
    let owner = ctx.site.user(OWNER);
    let a = submit(&owner, ctx.body.clone()).await?;
    let b = submit(&owner, ctx.body.clone()).await?;
    let done = vec![succeeded(&owner, &a).await?, succeeded(&owner, &b).await?];
    let read: u64 = done.iter().filter_map(|r| r["records"].as_u64()).sum();
    ensure!(
        (new..=2 * new).contains(&read),
        "racing runs read {read}: {done:?}"
    );
    exactly(ctx.site, ctx.sb, &ctx.lake, total).await?;
    Ok(done)
}

/// The password is in no answer and no control-plane table.
async fn no_password(ctx: &Ctx<'_>, kafka: &Kafka, results: &[Value]) -> Result<()> {
    let path = format!("{UC}/connections/{}", kafka.connection);
    let conn = ok("getConnection", ctx.site.admin().get(&path).await?)?;
    for shown in results.iter().chain([&conn]) {
        ensure!(
            !shown.to_string().contains(&kafka.password),
            "the password was returned: {shown}"
        );
    }
    ensure_absent(
        &ctx.site.control_dbs,
        &kafka.password,
        "the broker password",
    )
    .await
}

struct Ctx<'a> {
    site: &'a Site,
    sb: &'a Sandbox,
    /// The table as the worker names it (catalog attached as `lake`).
    lake: String,
    body: Value,
}

async fn suite(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    let stack = Stack::up()?;
    let rp = Redpanda::connect().await?;
    let opts = SiteOptions {
        members: vec![OWNER.into(), STRANGER.into()],
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, mode, opts).await?;
    let sb = site.sandbox(OWNER, &[]).await?;
    let topic = rp.topic(PARTITIONS).await?;
    rp.produce(&topic, PARTITIONS, 0..20).await?;
    let kafka = connection(&site, &rp).await?;
    let events = unique("events");
    let full = format!("{}.{}.{events}", sb.catalog, sb.schema);
    let ctx = Ctx {
        site: &site,
        sb: &sb,
        lake: format!("lake.{}.{events}", sb.schema),
        body: job_body(&kafka, &topic, &full),
    };
    // No USE CONNECTION: refused at submit.
    let (s, v) = site.user(STRANGER).post(JOBS, ctx.body.clone()).await?;
    ensure!(
        s == 403 && v.to_string().contains("PERMISSION_DENIED"),
        "no USE CONNECTION: HTTP {s} {v}"
    );
    // The first run creates the bronze table; the second finds nothing new.
    let mut results = vec![run(&ctx, 20, 20).await?, run(&ctx, 0, 20).await?];
    rp.produce(&topic, PARTITIONS, 20..27).await?;
    results.extend(race(&ctx, 7, 27).await?);
    no_password(&ctx, &kafka, &results).await
}

// covers("AC-STREAM-01")
#[tokio::test]
async fn stream_ingest_appends_topics_exactly_once_in_saas() {
    suite(SiteMode::Saas).await.unwrap();
}

// covers("AC-STREAM-01")
#[tokio::test]
async fn stream_ingest_appends_topics_exactly_once_in_hybrid() {
    suite(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-STREAM-01")
#[tokio::test]
async fn stream_ingest_appends_topics_exactly_once_in_byoc() {
    suite(SiteMode::Byoc).await.unwrap();
}
