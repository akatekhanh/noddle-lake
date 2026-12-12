//! Phase-10 product gate (AC-PROD-01) in saas, hybrid and byoc: an account
//! without the ai product refuses every ai operation with
//! PERMISSION_DENIED while lakehouse operations and the shared catalog work;
//! a platform admin enabling ai opens them without moving anything (byoc:
//! once the deployment pulls the change). The reverse holds too: an
//! ai-only account refuses lakehouse operations.

use anyhow::{Result, ensure};
use lake_e2e::clients::lake::ok;
use lake_e2e::harness::byoc::{PULL_WAIT, deployment};
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::tenancy::PRODUCTS;
use lake_e2e::harness::{Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const MEMBER: &str = "e2e_prod_member";
const SERVING: &str = "/1.0/lake/serving-endpoints";
const VECTOR_ENDPOINTS: &str = "/1.0/lake/vector-search/endpoints";

fn denied(reply: &(u16, Value)) -> bool {
    reply.0 == 403 && reply.1.to_string().contains("PERMISSION_DENIED")
}

/// Every ai operation of the control plane the member tries.
async fn ai_ops(site: &Site) -> Result<Vec<(&'static str, (u16, Value))>> {
    let m = site.user(MEMBER);
    let vs = json!({ "name": unique("vs").replace('_', "-") });
    Ok(vec![
        ("listServingEndpoints", m.get(SERVING).await?),
        (
            "createVectorSearchEndpoint",
            m.post(VECTOR_ENDPOINTS, vs).await?,
        ),
        ("listVectorSearchEndpoints", m.get(VECTOR_ENDPOINTS).await?),
        (
            "listFeatureTables",
            m.get("/1.0/lake/feature-tables").await?,
        ),
    ])
}

/// Waits until the account's own metastore lists `products`.
async fn wait_products(site: &Site, products: &[&str]) -> Result<()> {
    let deadline = Instant::now() + PULL_WAIT;
    loop {
        let summary = site.tenant.admin().account_summary().await?;
        let mut have: Vec<&str> = summary["products"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut want = products.to_vec();
        have.sort_unstable();
        want.sort_unstable();
        if have == want {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "products never became {products:?}: {summary}"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn gate(stack: &Stack, site: &Site) -> Result<()> {
    for (op, reply) in ai_ops(site).await? {
        ensure!(denied(&reply), "{op} without ai: {reply:?}");
    }
    let sb = site.sandbox(MEMBER, &[]).await?;
    let lake = format!("lake.{}.{}", sb.schema, unique("t"));
    site.sql_ok(
        MEMBER,
        &sb.catalog,
        &format!("CREATE TABLE {lake} AS SELECT 1 AS id"),
    )
    .await?;
    ok(
        "listCatalogs",
        site.user(MEMBER).get("/2.1/unity-catalog/catalogs").await?,
    )?;

    stack
        .platform()
        .update_account_ok(&site.tenant.id, json!({ "products": PRODUCTS }))
        .await?;
    wait_products(site, &PRODUCTS).await?;
    for (op, reply) in ai_ops(site).await? {
        ensure!((200..300).contains(&reply.0), "{op} with ai: {reply:?}");
    }
    let job = site
        .sql_ok(MEMBER, &sb.catalog, &format!("SELECT * FROM {lake}"))
        .await?;
    ensure!(
        job["result"]["row_counts"] == json!([1]),
        "nothing moved: {job}"
    );
    Ok(())
}

/// An ai-only account refuses lakehouse operations, not the catalog.
async fn ai_only(site: &Site) -> Result<()> {
    let m = site.user(MEMBER);
    let (s, v) = m.submit_sql_on("main", "SELECT 1", None).await?;
    ensure!(
        denied(&(s, v.clone())),
        "submitJob without lakehouse: HTTP {s} {v}"
    );
    let (s, v) = m.get("/1.0/lake/workflows").await?;
    ensure!(
        denied(&(s, v.clone())),
        "listWorkflows without lakehouse: HTTP {s} {v}"
    );
    ok("listCatalogs", m.get("/2.1/unity-catalog/catalogs").await?)?;
    ok("listServingEndpoints", m.get(SERVING).await?)?;
    Ok(())
}

fn options(products: &[&'static str]) -> SiteOptions {
    SiteOptions {
        products: Some(products.to_vec()),
        members: vec![MEMBER.into()],
        ..SiteOptions::default()
    }
}

async fn run(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    let stack = Stack::up()?;
    if mode == SiteMode::Byoc {
        let d = deployment()?;
        let narrow = json!({ "products": ["lakehouse"] });
        stack
            .platform()
            .update_account_ok(&d.account.id, narrow)
            .await?;
    }
    let site = Site::open(&stack, mode, options(&["lakehouse"])).await?;
    if mode == SiteMode::Byoc {
        wait_products(&site, &["lakehouse"]).await?;
    }
    let result = gate(&stack, &site).await;
    if mode == SiteMode::Byoc {
        let all = json!({ "products": PRODUCTS });
        let _ = stack
            .platform()
            .update_account_ok(&site.tenant.id, all)
            .await;
    }
    result?;
    drop(site);
    if mode != SiteMode::Byoc {
        let other = Site::open(&stack, mode, options(&["ai"])).await?;
        ai_only(&other).await?;
    }
    Ok(())
}

// covers("AC-PROD-01")
#[tokio::test]
async fn the_ai_product_gates_ai_operations_in_saas() {
    run(SiteMode::Saas).await.unwrap();
}

// covers("AC-PROD-01")
#[tokio::test]
async fn the_ai_product_gates_ai_operations_in_hybrid() {
    run(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-PROD-01")
#[tokio::test]
async fn the_ai_product_gates_ai_operations_in_byoc() {
    run(SiteMode::Byoc).await.unwrap();
}
