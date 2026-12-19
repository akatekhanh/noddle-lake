//! Phase-14 AI functions in SQL (business-spec ai.ai_functions), in saas,
//! through the real query gateway, AI gateway and a fake OpenAI-compatible
//! provider started by the test:
//! - a CAN_QUERY holder runs `ai_query` on a SQL warehouse and gets the
//!   provider's completion; a member without CAN_QUERY gets the statement
//!   FAILED with PERMISSION_DENIED naming the endpoint, and with
//!   fail_on_error false a row error instead (AC-AI14-01);
//! - `ai_similarity` uses the workspace's default embedding endpoint
//!   (updateAiFunctionSettings by the workspace admin) (AC-AI14-02);
//! - batch inference as a sql job (P14c): `CREATE TABLE .. AS SELECT
//!   ai_query(.., fail_on_error false)` writes one row per source row with
//!   the response for a CAN_QUERY holder and the row's error otherwise, and
//!   the job reports its rows done and failed (Job.ai_usage) (AC-AI14-05).

mod support_ai;

use anyhow::{Result, ensure};
use lake_e2e::clients::data_plane::Gateway;
use lake_e2e::clients::lake::{expect, ok};
use lake_e2e::harness::phase5::run_sql_ok;
use lake_e2e::harness::phase5::text;
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::tenancy::FIRST_ADMIN;
use lake_e2e::harness::{Stack, exclusive, unique};
use serde_json::{Value, json};
use support_ai::Provider;

const OWNER: &str = "e2e_aisql_owner";
const ASKER: &str = "e2e_aisql_asker";
const STRANGER: &str = "e2e_aisql_stranger";
const SERVING: &str = "/1.0/lake/serving-endpoints";
const UC: &str = "/2.1/unity-catalog";

/// An OPENAI_COMPATIBLE connection to the provider (key put through the
/// query gateway) the owner may use; its name and key.
async fn connection(site: &Site, provider: &Provider) -> Result<(String, String)> {
    let admin = site.admin();
    let conn = unique("llm");
    let body = json!({ "name": conn, "connection_type": "OPENAI_COMPATIBLE",
                       "options": { "base_url": provider.base_url } });
    ok(
        "createConnection",
        admin.post(&format!("{UC}/connections"), body).await?,
    )?;
    let gw = Gateway::new(&site.gateway, &site.data_token(FIRST_ADMIN).await?);
    let key = format!("sk-{}", unique("k"));
    let (s, v) = gw
        .put_connection_secrets(&conn, json!({ "api_key": key }))
        .await?;
    ensure!(
        (200..300).contains(&s),
        "putConnectionSecrets: HTTP {s} {v}"
    );
    admin
        .grant("connection", &conn, OWNER, &["USE CONNECTION"])
        .await?;
    Ok((conn, key))
}

/// Endpoint `prefix-…` of `task`, CAN_QUERY for the asker; its name.
async fn endpoint(site: &Site, prefix: &str, conn: &str, task: &str) -> Result<String> {
    let name = unique(prefix).replace('_', "-");
    let body = json!({
        "name": name,
        "served_entities": [{ "name": "primary",
            "external_model": { "connection": conn, "provider_model": "gpt-test", "task": task } }],
        "traffic": [{ "served_entity": "primary", "percentage": 100 }],
    });
    let made = ok(
        "createServingEndpoint",
        site.user(OWNER).post(SERVING, body).await?,
    )?;
    let id = text(&made, "id")?;
    let acl =
        json!({ "access_control_list": [{ "principal": ASKER, "permission_level": "CAN_QUERY" }] });
    ok(
        "grant CAN_QUERY",
        site.user(OWNER)
            .patch(
                &format!("/1.0/lake/permissions/serving-endpoints/{id}"),
                acl,
            )
            .await?,
    )?;
    Ok(name)
}

/// A SQL warehouse both members may use.
async fn warehouse(site: &Site) -> Result<String> {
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
    for who in [ASKER, STRANGER] {
        owner.grant_compute(&wh, who, "CAN_USE").await?;
    }
    Ok(wh)
}

async fn statement(site: &Site, who: &str, wh: &str, sql: &str) -> Result<Value> {
    Gateway::new(&site.gateway, &site.data_token(who).await?)
        .run(wh, sql)
        .await
}

async fn ai_query(site: &Site, wh: &str, chat: &str, provider: &Provider) -> Result<()> {
    let sql = format!("SELECT ai_query('{chat}', 'say hi') AS answer");
    let done = statement(site, ASKER, wh, &sql).await?;
    ensure!(done["status"] == json!("succeeded"), "{done}");
    ensure!(
        done.to_string().contains(&provider.completion),
        "the completion comes back: {done}"
    );
    let refused = statement(site, STRANGER, wh, &sql).await?;
    let error = refused.to_string();
    ensure!(
        refused["status"] == json!("failed")
            && error.contains("PERMISSION_DENIED")
            && error.contains(chat),
        "no CAN_QUERY names the endpoint: {refused}"
    );
    let per_row = format!(
        "SELECT r.response IS NULL AS no_answer, r.error_message FROM \
         (SELECT ai_query('{chat}', 'say hi', '{{\"fail_on_error\": false}}') AS r) s"
    );
    let rows = statement(site, STRANGER, wh, &per_row).await?;
    ensure!(rows["status"] == json!("succeeded"), "{rows}");
    let row = &rows["rows"][0];
    ensure!(
        row[0] == json!(true)
            && row[1]
                .as_str()
                .is_some_and(|m| m.contains("PERMISSION_DENIED")),
        "the error lands in the row: {rows}"
    );
    Ok(())
}

async fn task_default(site: &Site, wh: &str, embed: &str) -> Result<()> {
    let sql = "SELECT ai_similarity('apple', 'apple') AS same";
    let before = statement(site, ASKER, wh, sql).await?;
    ensure!(
        before["status"] == json!("failed") && before.to_string().contains("FAILED_PRECONDITION"),
        "no default yet: {before}"
    );
    let path = format!("/1.0/lake/workspaces/{}/ai-functions", site.workspace_id);
    let (s, v) = site
        .user(ASKER)
        .put(&path, json!({ "embedding_endpoint": embed }))
        .await?;
    ensure!(s == 403, "a member cannot set defaults: HTTP {s} {v}");
    ok(
        "updateAiFunctionSettings",
        site.admin()
            .put(&path, json!({ "embedding_endpoint": embed }))
            .await?,
    )?;
    let after = statement(site, ASKER, wh, sql).await?;
    ensure!(
        after["status"] == json!("succeeded") && after["rows"] == json!([[1.0]]),
        "{after}"
    );
    Ok(())
}

/// Rows of `sql` (a sql job of `who`) as the job reports them.
async fn rows_of(site: &Site, who: &str, catalog: &str, sql: &str) -> Result<Value> {
    let done = run_sql_ok(&site.user(who), catalog, sql).await?;
    Ok(done["result"]["row_counts"].clone())
}

/// AC-AI14-05: batch inference as a job, as a CAN_QUERY holder (every row
/// answered) and as a member without it (every row's error in the row).
async fn batch_job(site: &Site, chat: &str, provider: &Provider) -> Result<()> {
    let sb = site.sandbox(ASKER, &[]).await?;
    let privs = [
        "USE CATALOG",
        "USE SCHEMA",
        "CREATE TABLE",
        "SELECT",
        "MODIFY",
    ];
    site.admin()
        .grant("catalog", &sb.catalog, STRANGER, &privs)
        .await?;
    let docs = format!("lake.{}.{}", sb.schema, unique("docs"));
    let seed = format!(
        "CREATE TABLE {docs} AS SELECT * FROM (VALUES (1, 'one'), (2, 'two'), (3, 'three')) t(id, body)"
    );
    run_sql_ok(&site.user(ASKER), &sb.catalog, &seed).await?;
    let answered = format!("r.response = '{}'", provider.completion);
    let refused = "r.response IS NULL AND r.error_message LIKE '%PERMISSION_DENIED%'";
    for (who, failed, kept) in [(ASKER, 0, answered.as_str()), (STRANGER, 3, refused)] {
        let out = format!("lake.{}.{}", sb.schema, unique("answers"));
        let sql = format!(
            "CREATE TABLE {out} AS SELECT id, ai_query('{chat}', body, '{{\"fail_on_error\": false}}') AS r FROM {docs}"
        );
        let done = run_sql_ok(&site.user(who), &sb.catalog, &sql).await?;
        let usage = &done["ai_usage"];
        ensure!(
            usage["rows"] == json!(3)
                && usage["failed_rows"] == json!(failed)
                && usage["calls"].as_u64().is_some_and(|c| c >= 1),
            "{who}: the job reports rows done and failed: {done}"
        );
        let check = format!("SELECT id FROM {out} WHERE {kept}");
        let rows = rows_of(site, who, &sb.catalog, &check).await?;
        ensure!(
            rows == json!([3]),
            "{who}: one target row per source row: {rows}"
        );
    }
    Ok(())
}

// covers("AC-AI14-01")
// covers("AC-AI14-02")
// covers("AC-AI14-05")
#[tokio::test]
async fn ai_functions_run_on_a_warehouse_as_the_caller_in_saas() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let provider = support_ai::start().await.unwrap();
    let opts = SiteOptions {
        members: vec![OWNER.into(), ASKER.into(), STRANGER.into()],
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, SiteMode::Saas, opts).await.unwrap();
    let (conn, key) = connection(&site, &provider).await.unwrap();
    let chat = endpoint(&site, "chat", &conn, "chat").await.unwrap();
    let embed = endpoint(&site, "embed", &conn, "embeddings").await.unwrap();
    let wh = warehouse(&site).await.unwrap();
    ai_query(&site, &wh, &chat, &provider).await.unwrap();
    assert!(
        provider.saw(&format!("Bearer {key}")),
        "the provider is called with the connection's key"
    );
    batch_job(&site, &chat, &provider).await.unwrap();
    task_default(&site, &wh, &embed).await.unwrap();
}
