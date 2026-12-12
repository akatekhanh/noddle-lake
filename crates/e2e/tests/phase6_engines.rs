//! Phase-6 engine gate (ADR-027, ADR-028; AC-COMP-04, AC-COMP-05) in saas,
//! hybrid and byoc: an attached Trino warehouse is PERMISSION_DENIED until a
//! platform admin enables the add-on for the account; a kind Trino does not
//! run is INVALID_PARAMETER_VALUE and managed Trino FAILED_PRECONDITION.
//! Once enabled, the warehouse gets a compute principal, connection settings
//! (no secret) and a secret shown once; the engine authenticates with it and
//! reaches tables through Iceberg REST with only its principal's grants and
//! never a base table with a row filter. Disabling the add-on stops the
//! compute and refuses the engine and new computes.
//!
//! In saas and byoc the engine gets short-lived vended credentials; in
//! hybrid the control plane holds no storage key, so it gets none (the
//! phase-3 rule for external engines).

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::lake::{compute_path, expect};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::byoc::PULL_WAIT;
use lake_e2e::harness::phase5::text;
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::tenancy::ensure_error;
use lake_e2e::harness::{Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const OWNER: &str = "e2e_eng_owner";

fn warehouse(run_mode: &str) -> Value {
    json!({ "name": unique("trino").replace('_', "-"), "engine": "trino",
            "kind": "sql_warehouse", "run_mode": run_mode })
}

/// Sets the account's add-on engines on the platform and waits until the
/// metastore serving the account lists exactly them (byoc: a pull later).
async fn set_engines(stack: &Stack, site: &Site, engines: &[&str]) -> Result<()> {
    let body = json!({ "engines": engines });
    stack
        .platform()
        .update_account_ok(&site.tenant.id, body)
        .await?;
    let want_trino = engines.contains(&"trino");
    let deadline = Instant::now() + PULL_WAIT;
    loop {
        let listed = site.user(OWNER).get_ok("/1.0/lake/engines").await?;
        let has = listed["engines"]
            .as_array()
            .is_some_and(|es| es.iter().any(|e| e["name"] == json!("trino")));
        if has == want_trino {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "engines never became {engines:?}: {listed}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// A table of the sandbox, written by a job; returns its short name.
async fn table(site: &Site, catalog: &str, schema: &str) -> Result<String> {
    let name = unique("t");
    let full = format!("lake.{schema}.{name}");
    site.sql_ok(
        OWNER,
        catalog,
        &format!("CREATE TABLE {full} (id INTEGER, owner VARCHAR)"),
    )
    .await?;
    site.sql_ok(
        OWNER,
        catalog,
        &format!("INSERT INTO {full} VALUES (1, 'a'), (2, 'b')"),
    )
    .await?;
    Ok(name)
}

fn storage_secret(load: &Value) -> Option<String> {
    let mut cfg = load["config"].as_object().cloned().unwrap_or_default();
    if let Some(sc) = load["storage-credentials"]
        .as_array()
        .and_then(|a| a.first())
    {
        cfg.extend(sc["config"].as_object().cloned().unwrap_or_default());
    }
    cfg.get("s3.secret-access-key")
        .and_then(Value::as_str)
        .map(String::from)
}

/// What the engine may read: nothing before grants; the table after; a
/// policy-protected table never; vended credentials short-lived (saas,
/// byoc) or none at all (hybrid).
async fn engine_reads(site: &Site, engine: &Api, principal: &str) -> Result<()> {
    let sb = site.sandbox(OWNER, &[]).await?;
    let plain = table(site, &sb.catalog, &sb.schema).await?;
    let guarded = table(site, &sb.catalog, &sb.schema).await?;
    let (s, v) = engine.load_table(&sb.catalog, &sb.schema, &plain).await?;
    ensure!(s == 403 || s == 404, "no grants yet: HTTP {s} {v}");

    let privileges = ["USE CATALOG", "USE SCHEMA", "SELECT", "EXTERNAL USE SCHEMA"];
    site.tenant
        .admin()
        .grant("catalog", &sb.catalog, principal, &privileges)
        .await?;
    let full = format!("{}.{}.{guarded}", sb.catalog, sb.schema);
    site.user(OWNER)
        .set_row_filter(&full, "owner = 'a'")
        .await?;

    let (s, load) = engine.load_table(&sb.catalog, &sb.schema, &plain).await?;
    if site.mode == SiteMode::Hybrid {
        ensure!(
            s == 403,
            "hybrid: no credentials from the control plane: HTTP {s} {load}"
        );
        ensure!(storage_secret(&load).is_none(), "{load}");
    } else {
        ensure!(s == 200, "granted: HTTP {s} {load}");
        ensure!(
            storage_secret(&load).is_some(),
            "vended credentials: {load}"
        );
        let cfg = load["storage-credentials"][0]["config"].clone();
        let exp: i64 = cfg["s3.session-token-expires-at-ms"]
            .as_str()
            .or(load["config"]["s3.session-token-expires-at-ms"].as_str())
            .and_then(|e| e.parse().ok())
            .context("expiry of the vended credentials")?;
        let ttl = exp - chrono::Utc::now().timestamp_millis();
        ensure!(ttl > 0 && ttl <= 3_630_000, "short-lived: {ttl} ms");
    }
    let (s, v) = engine.load_table(&sb.catalog, &sb.schema, &guarded).await?;
    ensure!(s == 403, "a row-filtered base table: HTTP {s} {v}");
    Ok(())
}

/// Before the add-on: refused; a kind Trino does not run is invalid.
async fn refusals(stack: &Stack, site: &Site) -> Result<()> {
    let owner = site.user(OWNER);
    set_engines(stack, site, &[]).await?;
    let off = owner.create_compute(warehouse("attached")).await?;
    ensure_error("add-on not enabled", &off, 403, "PERMISSION_DENIED")?;
    let pool = json!({ "name": unique("tp").replace('_', "-"), "engine": "trino",
                       "kind": "job_pool", "run_mode": "attached" });
    let kind = owner.create_compute(pool).await?;
    ensure_error(
        "trino runs no job pool",
        &kind,
        400,
        "INVALID_PARAMETER_VALUE",
    )
}

/// The engine's identity: compute id, principal, client id and secret.
struct Attached {
    id: String,
    principal: String,
    client: String,
    secret: String,
}

/// With the add-on: managed is refused, attached gets a principal,
/// connection settings and a secret shown once.
async fn attach(stack: &Stack, site: &Site) -> Result<Attached> {
    let owner = site.user(OWNER);
    set_engines(stack, site, &["trino"]).await?;
    let managed = owner.create_compute(warehouse("managed")).await?;
    ensure_error(
        "managed trino (ADR-028)",
        &managed,
        400,
        "FAILED_PRECONDITION",
    )?;
    let c = expect(
        "createCompute",
        owner.create_compute(warehouse("attached")).await?,
        201,
    )?;
    let id = text(&c, "id")?.to_string();
    let principal = text(&c, "principal")?.to_string();
    ensure!(principal == format!("compute-{id}"), "{c}");
    let conn = expect(
        "getComputeConnection",
        owner.get(&compute_path(&id, "/connection")).await?,
        200,
    )?;
    ensure!(
        conn["iceberg_rest_url"].is_string() && conn["uc_url"].is_string(),
        "{conn}"
    );
    ensure!(conn["principal"] == json!(principal), "{conn}");
    let issued = expect(
        "rotateComputeSecret",
        owner.post(&compute_path(&id, "/secret"), json!({})).await?,
        200,
    )?;
    let secret = text(&issued, "client_secret")?.to_string();
    let client = text(&issued, "client_id")?.to_string();
    let again = owner.get(&compute_path(&id, "/connection")).await?;
    ensure!(
        !again.1.to_string().contains(&secret),
        "the secret is shown once"
    );
    Ok(Attached {
        id,
        principal,
        client,
        secret,
    })
}

async fn gate(stack: &Stack, site: &Site) -> Result<()> {
    refusals(stack, site).await?;
    let a = attach(stack, site).await?;
    let base = &site.tenant.base;
    let engine = Api::new(base, &format!("compute:{}:{}", a.client, a.secret));
    let wrong = Api::new(base, &format!("compute:{}:nope", a.client));
    let (s, _) = wrong.get("/2.1/unity-catalog/catalogs").await?;
    ensure!(s == 401, "a wrong secret: HTTP {s}");
    expect(
        "listCatalogs as the engine",
        engine.get("/2.1/unity-catalog/catalogs").await?,
        200,
    )?;
    engine_reads(site, &engine, &a.principal).await?;

    set_engines(stack, site, &[]).await?;
    let (s, v) = engine.get("/2.1/unity-catalog/catalogs").await?;
    ensure!(s == 403, "disabled add-on refuses the engine: HTTP {s} {v}");
    let owner = site.user(OWNER);
    owner
        .wait_compute(&a.id, Duration::from_secs(30), |c| {
            c["state"] == json!("stopped")
        })
        .await?;
    let refused = owner.create_compute(warehouse("attached")).await?;
    ensure_error("disabled again", &refused, 403, "PERMISSION_DENIED")?;
    Ok(())
}

async fn run(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    let stack = Stack::up()?;
    let opts = SiteOptions {
        members: vec![OWNER.into()],
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, mode, opts).await?;
    let result = gate(&stack, &site).await;
    if mode == SiteMode::Byoc {
        // The deployment is shared by the binary: leave it as found.
        let _ = set_engines(&stack, &site, &[]).await;
    }
    result
}

// covers("AC-COMP-04")
// covers("AC-COMP-05")
#[tokio::test]
async fn the_trino_add_on_gates_attached_computes_in_saas() {
    run(SiteMode::Saas).await.unwrap();
}

// covers("AC-COMP-04")
// covers("AC-COMP-05")
#[tokio::test]
async fn the_trino_add_on_gates_attached_computes_in_hybrid() {
    run(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-COMP-04")
// covers("AC-COMP-05")
#[tokio::test]
async fn the_trino_add_on_gates_attached_computes_in_byoc() {
    run(SiteMode::Byoc).await.unwrap();
}
