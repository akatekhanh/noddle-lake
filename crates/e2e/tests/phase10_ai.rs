//! Phase-10 exit criteria (architecture rollout.phase_10): AC-AI-01..04 in
//! saas, hybrid and byoc, through the AI gateway of each mode's data plane
//! and a fake OpenAI-compatible provider started by the test.
//!
//! Per mode:
//! - AC-AI-01/02: an OPENAI_COMPATIBLE connection gets its api_key through
//!   the query gateway (putConnectionSecrets); the owner (USE CONNECTION)
//!   creates chat and embeddings endpoints; a member without USE CONNECTION
//!   cannot, and a registered model version is FAILED_PRECONDITION. A
//!   CAN_QUERY holder chats (whole and streamed) and embeds, the provider
//!   gets the key, nothing returns it; a member without CAN_QUERY is
//!   refused; past a rate limit the gateway answers 429 RESOURCE_EXHAUSTED.
//! - AC-AI-03: prompts, completions and the key are in no control-plane
//!   table; the data plane's payload log has the prompt; the control plane
//!   counts usage.
//! - AC-AI-04: a vector index over a small table syncs (and re-syncs after
//!   an insert) through a vector_sync job on the agent, answers a top-k
//!   query for a principal with SELECT on it, refuses one without, and is
//!   refused on a table with a row filter.

mod support_ai;

use anyhow::{Result, ensure};
use lake_e2e::clients::data_plane::Gateway;
use lake_e2e::clients::lake::ok;
use lake_e2e::harness::leaks::ensure_absent;
use lake_e2e::harness::phase5::text;
use lake_e2e::harness::site::{Site, SiteMode, SiteOptions};
use lake_e2e::harness::tenancy::FIRST_ADMIN;
use lake_e2e::harness::{Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support_ai::Provider;

const OWNER: &str = "e2e_ai_owner";
const ASKER: &str = "e2e_ai_asker";
const STRANGER: &str = "e2e_ai_stranger";
const SERVING: &str = "/1.0/lake/serving-endpoints";
const VECTOR: &str = "/1.0/lake/vector-search";
const UC: &str = "/2.1/unity-catalog";

fn endpoint(name: &str, connection: &str, task: &str, extra: Value) -> Value {
    let mut body = json!({
        "name": name,
        "served_entities": [{ "name": "primary",
            "external_model": { "connection": connection, "provider_model": "gpt-test", "task": task } }],
        "traffic": [{ "served_entity": "primary", "percentage": 100 }],
        "payload_logging": true,
    });
    for (k, v) in extra.as_object().into_iter().flatten() {
        body[k] = v.clone();
    }
    body
}

async fn grant_query(site: &Site, endpoint: &Value, who: &str) -> Result<()> {
    let id = text(endpoint, "id")?;
    let body =
        json!({ "access_control_list": [{ "principal": who, "permission_level": "CAN_QUERY" }] });
    let path = format!("/1.0/lake/permissions/serving-endpoints/{id}");
    ok(
        "grant CAN_QUERY",
        site.user(OWNER).patch(&path, body).await?,
    )?;
    Ok(())
}

struct Served {
    chat: String,
    embed: String,
    key: String,
    prompt: String,
}

/// An OPENAI_COMPATIBLE connection to the provider, its key put through
/// the query gateway; a secret option sent to the control plane is refused.
async fn connection(site: &Site, provider: &Provider) -> Result<(String, String)> {
    let admin = site.admin();
    let conn = unique("llm");
    let options = json!({ "base_url": provider.base_url });
    let body = json!({ "name": conn, "connection_type": "OPENAI_COMPATIBLE", "options": options });
    ok(
        "createConnection",
        admin.post(&format!("{UC}/connections"), body).await?,
    )?;
    let refused = json!({ "name": unique("bad"), "connection_type": "OPENAI_COMPATIBLE",
                          "options": { "api_key": "inline" } });
    let (s, v) = admin.post(&format!("{UC}/connections"), refused).await?;
    ensure!(
        s == 400,
        "a secret option in the control plane: HTTP {s} {v}"
    );
    let key = format!("sk-{}", unique("byok"));
    let gw = Gateway::new(&site.gateway, &site.data_token(FIRST_ADMIN).await?);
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

/// Creates endpoint `prefix-…` as the owner; returns its name.
async fn create_endpoint(
    site: &Site,
    prefix: &str,
    conn: &str,
    task: &str,
    extra: Value,
) -> Result<String> {
    let name = unique(prefix).replace('_', "-");
    let body = endpoint(&name, conn, task, extra);
    let made = ok(
        "createServingEndpoint",
        site.user(OWNER).post(SERVING, body).await?,
    )?;
    grant_query(site, &made, ASKER).await?;
    Ok(name)
}

/// AC-AI-01: the creator's USE CONNECTION; no hosted model versions.
async fn creator_rights(site: &Site, sb: &Sandbox, conn: &str) -> Result<()> {
    let body = endpoint(&unique("chat").replace('_', "-"), conn, "chat", json!({}));
    let (s, v) = site.user(STRANGER).post(SERVING, body).await?;
    ensure!(s == 403, "the creator needs USE CONNECTION: HTTP {s} {v}");
    let owner = site.user(OWNER);
    let name = unique("m");
    let m = json!({ "catalog_name": sb.catalog, "schema_name": sb.schema, "name": name });
    ok(
        "createRegisteredModel",
        owner.post(&format!("{UC}/models"), m).await?,
    )?;
    let model = format!("{}.{}.{name}", sb.catalog, sb.schema);
    let got = ok(
        "getRegisteredModel",
        owner.get(&format!("{UC}/models/{model}")).await?,
    )?;
    let source = format!(
        "{}/v1/",
        text(&got, "storage_location")?.trim_end_matches('/')
    );
    ok(
        "createModelVersion",
        owner
            .post(
                &format!("{UC}/models/{model}/versions"),
                json!({ "source": source }),
            )
            .await?,
    )?;
    let hosted = json!({ "name": unique("hosted").replace('_', "-"),
        "served_entities": [{ "name": "m", "entity_name": model, "entity_version": "1" }] });
    let (s, v) = owner.post(SERVING, hosted).await?;
    ensure!(
        s == 400 && v.to_string().contains("FAILED_PRECONDITION"),
        "a model version: HTTP {s} {v}"
    );
    Ok(())
}

/// AC-AI-02: chat, stream and embeddings for a CAN_QUERY holder with the
/// connection's key, which never comes back; others are refused.
async fn ask(site: &Site, provider: &Provider, served: &Served) -> Result<()> {
    let asker = Gateway::new(&site.ai_gateway, &site.data_token(ASKER).await?);
    let (s, whole) = asker.chat(&served.chat, &served.prompt, false).await?;
    ensure!(
        s == 200 && whole.contains(&provider.completion),
        "chat: HTTP {s} {whole}"
    );
    let (s, stream) = asker.chat(&served.chat, &served.prompt, true).await?;
    ensure!(
        s == 200 && stream.contains(&provider.completion) && stream.contains("[DONE]"),
        "stream: {stream}"
    );
    let (s, vectors) = asker.embeddings(&served.embed, "apple pie").await?;
    ensure!(
        s == 200 && vectors["data"][0]["embedding"] == json!([1.0, 0.0, 0.0]),
        "{vectors}"
    );
    for text in [&whole, &stream, &vectors.to_string()] {
        ensure!(!text.contains(&served.key), "the key came back: {text}");
    }
    ensure!(
        provider.saw(&format!("Bearer {}", served.key)),
        "the provider gets the connection's key"
    );
    let stranger = Gateway::new(&site.ai_gateway, &site.data_token(STRANGER).await?);
    let (s, v) = stranger.chat(&served.chat, &served.prompt, false).await?;
    ensure!(s == 403, "no CAN_QUERY: HTTP {s} {v}");
    Ok(())
}

/// AC-AI-02: past the endpoint's rate limit, RESOURCE_EXHAUSTED.
async fn rate_limit(site: &Site, limited: &str) -> Result<()> {
    let asker = Gateway::new(&site.ai_gateway, &site.data_token(ASKER).await?);
    let mut codes = Vec::new();
    for _ in 0..3 {
        let (s, v) = asker.chat(limited, "count me", false).await?;
        codes.push(s);
        if s == 429 {
            ensure!(v.contains("RESOURCE_EXHAUSTED"), "{v}");
        }
    }
    ensure!(codes == [200, 200, 429], "rate limit 2 a minute: {codes:?}");
    Ok(())
}

/// AC-AI-01 and AC-AI-02.
async fn serving(site: &Site, sb: &Sandbox, provider: &Provider) -> Result<Served> {
    let (conn, key) = connection(site, provider).await?;
    creator_rights(site, sb, &conn).await?;
    let served = Served {
        chat: create_endpoint(site, "chat", &conn, "chat", json!({})).await?,
        embed: create_endpoint(site, "embed", &conn, "embeddings", json!({})).await?,
        key,
        prompt: unique("promptmarker"),
    };
    let limits =
        json!({ "rate_limits": [{ "key": "principal", "calls": 2, "renewal_period": "minute" }] });
    let limited = create_endpoint(site, "limited", &conn, "chat", limits).await?;
    let shown = site
        .user(OWNER)
        .get(&format!("{SERVING}/{}", served.chat))
        .await?;
    ensure!(!shown.1.to_string().contains(&served.key), "{shown:?}");
    ask(site, provider, &served).await?;
    rate_limit(site, &limited).await?;
    Ok(served)
}

/// AC-AI-03: where prompts, completions, the key and usage live.
async fn placement(site: &Site, served: &Served, provider: &Provider) -> Result<()> {
    let usage = format!("{SERVING}/{}/usage", served.chat);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let u = ok(
            "getServingEndpointUsage",
            site.user(OWNER).get(&usage).await?,
        )?;
        let requests: i64 = u["buckets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| b["requests"].as_i64())
            .sum();
        if requests >= 2 {
            break;
        }
        ensure!(Instant::now() < deadline, "usage never counted: {u}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    for (needle, what) in [
        (served.prompt.as_str(), "a prompt"),
        (provider.completion.as_str(), "a completion"),
        (served.key.as_str(), "the provider key"),
    ] {
        ensure_absent(&site.control_dbs, needle, what).await?;
    }
    let logged = site.dirs.logged_text();
    ensure!(
        logged.contains(&served.prompt),
        "the data plane's payload log has the prompt"
    );
    ensure!(!logged.contains(&served.key), "the key is never logged");
    Ok(())
}

async fn wait_index(site: &Site, name: &str, rows: i64) -> Result<Value> {
    let path = format!("{VECTOR}/indexes/{name}");
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let idx = ok("getVectorIndex", site.user(OWNER).get(&path).await?)?;
        if idx["status"] == json!("ONLINE") && idx["indexed_rows"] == json!(rows) {
            return Ok(idx);
        }
        ensure!(idx["status"] != json!("FAILED"), "{idx}");
        ensure!(
            Instant::now() < deadline,
            "index never synced {rows} rows: {idx}"
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// AC-AI-04.
async fn vectors(site: &Site, sb: &Sandbox, served: &Served) -> Result<()> {
    let owner = site.user(OWNER);
    let docs = unique("docs");
    let lake = format!("lake.{}.{docs}", sb.schema);
    site.sql_ok(OWNER, &sb.catalog, &format!(
        "CREATE TABLE {lake} AS SELECT * FROM (VALUES (1, 'apple tart'), (2, 'banana bread'), (3, 'plain rice')) t(id, body)"
    ))
    .await?;
    let ep = unique("vs").replace('_', "-");
    ok(
        "createVectorSearchEndpoint",
        owner
            .post(&format!("{VECTOR}/endpoints"), json!({ "name": ep }))
            .await?,
    )?;
    let index = format!("{}.{}.{}", sb.catalog, sb.schema, unique("idx"));
    let source = format!("{}.{}.{docs}", sb.catalog, sb.schema);
    let body = json!({ "name": index, "endpoint_name": ep, "source_table": source,
        "primary_key": "id", "embedding_source_column": "body",
        "embedding_endpoint": served.embed, "sync": "triggered" });
    ok(
        "createVectorIndex",
        owner.post(&format!("{VECTOR}/indexes"), body).await?,
    )?;
    wait_index(site, &index, 3).await?;
    site.sql_ok(
        OWNER,
        &sb.catalog,
        &format!("INSERT INTO {lake} VALUES (4, 'apple juice')"),
    )
    .await?;
    ok(
        "syncVectorIndex",
        owner
            .post(&format!("{VECTOR}/indexes/{index}/sync"), json!({}))
            .await?,
    )?;
    wait_index(site, &index, 4).await?;
    top_k(site, sb, &index).await?;
    row_filter_refused(site, sb, &ep, served).await
}

/// SELECT on the index gates its top-k query.
async fn top_k(site: &Site, sb: &Sandbox, index: &str) -> Result<()> {
    let asker = Gateway::new(&site.ai_gateway, &site.data_token(ASKER).await?);
    let (s, v) = asker.query_index(index, "apple", 2).await?;
    ensure!(s == 403, "no SELECT on the index: HTTP {s} {v}");
    let admin = site.admin();
    admin
        .grant(
            "catalog",
            &sb.catalog,
            ASKER,
            &["USE CATALOG", "USE SCHEMA"],
        )
        .await?;
    admin.grant("table", index, ASKER, &["SELECT"]).await?;
    let (s, top) = asker.query_index(index, "apple", 2).await?;
    ensure!(s == 200, "queryVectorIndex: HTTP {s} {top}");
    let ids: Vec<String> = top["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            r[0].as_str()
                .map_or_else(|| r[0].to_string(), str::to_string)
        })
        .collect();
    ensure!(ids.len() == 2, "top-2: {top}");
    let mut sorted = ids.clone();
    sorted.sort();
    ensure!(sorted == ["1", "4"], "the apple rows rank first: {top}");
    Ok(())
}

/// No index over a table with a row filter.
async fn row_filter_refused(site: &Site, sb: &Sandbox, ep: &str, served: &Served) -> Result<()> {
    let owner = site.user(OWNER);
    let guarded = unique("guarded");
    let glake = format!("lake.{}.{guarded}", sb.schema);
    site.sql_ok(
        OWNER,
        &sb.catalog,
        &format!("CREATE TABLE {glake} AS SELECT 1 AS id, 'apple' AS body"),
    )
    .await?;
    let gfull = format!("{}.{}.{guarded}", sb.catalog, sb.schema);
    owner.set_row_filter(&gfull, "id > 0").await?;
    let body = json!({ "name": format!("{}.{}.{}", sb.catalog, sb.schema, unique("gidx")),
        "endpoint_name": ep, "source_table": gfull, "primary_key": "id",
        "embedding_source_column": "body", "embedding_endpoint": served.embed });
    let (s, v) = owner.post(&format!("{VECTOR}/indexes"), body).await?;
    ensure!(s == 400, "an index over a row-filtered table: HTTP {s} {v}");
    Ok(())
}

async fn suite(mode: SiteMode) -> Result<()> {
    let _serial = exclusive().await;
    let stack = Stack::up()?;
    let provider = support_ai::start().await?;
    let opts = SiteOptions {
        members: vec![OWNER.into(), ASKER.into(), STRANGER.into()],
        ..SiteOptions::default()
    };
    let site = Site::open(&stack, mode, opts).await?;
    let sb = site
        .sandbox(OWNER, &["CREATE FUNCTION", "CREATE MODEL"])
        .await?;
    let served = serving(&site, &sb, &provider).await?;
    placement(&site, &served, &provider).await?;
    vectors(&site, &sb, &served).await?;
    Ok(())
}

// covers("AC-AI-01")
// covers("AC-AI-02")
// covers("AC-AI-03")
// covers("AC-AI-04")
#[tokio::test]
async fn the_ai_gateway_serves_limits_and_searches_in_saas() {
    suite(SiteMode::Saas).await.unwrap();
}

// covers("AC-AI-01")
// covers("AC-AI-02")
// covers("AC-AI-03")
// covers("AC-AI-04")
#[tokio::test]
async fn the_ai_gateway_serves_limits_and_searches_in_hybrid() {
    suite(SiteMode::Hybrid).await.unwrap();
}

// covers("AC-AI-01")
// covers("AC-AI-02")
// covers("AC-AI-03")
// covers("AC-AI-04")
#[tokio::test]
async fn the_ai_gateway_serves_limits_and_searches_in_byoc() {
    suite(SiteMode::Byoc).await.unwrap();
}
