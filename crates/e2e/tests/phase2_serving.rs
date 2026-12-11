//! Phase-2 exit criteria for serving (ADR-007): a mart is copied into
//! ClickHouse at a pinned snapshot by an agent's serve_copy job, and the
//! query gateway serves it only to callers who may SELECT its source table,
//! as the workspace's read-only user, without ever returning a credential.

use lake_e2e::clients::gateway::{json_body, query};
use lake_e2e::harness::keys::serving_secret_dir;
use lake_e2e::harness::{AgentProcess, Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::Duration;

const OWNER: &str = "e2e_mart_owner";
const READER: &str = "e2e_mart_reader";

struct Lake {
    sb: Sandbox,
    /// `lake.<schema>.<table>` for the worker.
    table: String,
    /// `catalog.schema.table` for the API.
    full_name: String,
}

async fn lake_table(stack: &Stack) -> anyhow::Result<Lake> {
    let sb = stack.sandbox(OWNER, &[]).await?;
    let name = unique("orders");
    let table = format!("lake.{}.{name}", sb.schema);
    stack
        .worker(&sb.catalog, OWNER)?
        .sql(&format!(
            "CREATE TABLE {table} (id INTEGER, v VARCHAR, amount DOUBLE, flag BOOLEAN)"
        ))
        .sql(&format!(
            "INSERT INTO {table} VALUES (1, 'a', 1.5, true), (2, NULL, NULL, false), (3, 'c', -2.25, NULL)"
        ))
        .run()?
        .expect_ok();
    let full_name = format!("{}.{}.{name}", sb.catalog, sb.schema);
    Ok(Lake {
        sb,
        table,
        full_name,
    })
}

/// The lake table's rows at `snapshot`, read by a worker.
fn lake_rows(stack: &Stack, lake: &Lake, snapshot: i64) -> anyhow::Result<Vec<Value>> {
    let out = stack
        .worker(&lake.sb.catalog, OWNER)?
        .sql(&format!(
            "SELECT id, v, amount, flag FROM {} AT (VERSION => {snapshot}) ORDER BY id",
            lake.table
        ))
        .run()?
        .expect_ok();
    Ok(out.rows(0).into_iter().cloned().collect())
}

/// Creates the mart and waits for its first copy.
async fn served_mart(stack: &Stack, lake: &Lake) -> anyhow::Result<Value> {
    let api = stack.user(OWNER);
    let mart = api.create_mart(&unique("mart"), &lake.full_name).await?;
    wait_copy(stack, &mart).await?;
    Ok(mart)
}

async fn wait_copy(stack: &Stack, mart: &Value) -> anyhow::Result<()> {
    let job_id = mart["last_job_id"].as_str().unwrap_or_default();
    let api = stack.user(OWNER);
    let job = api.wait_job_done(job_id, Duration::from_secs(180)).await?;
    anyhow::ensure!(job["status"] == json!("succeeded"), "serve copy: {job}");
    Ok(())
}

fn target(mart: &Value) -> String {
    format!(
        "`{}`.`{}`",
        mart["target_database"].as_str().unwrap_or_default(),
        mart["target_table"].as_str().unwrap_or_default()
    )
}

async fn served_rows(stack: &Stack, mart: &Value) -> anyhow::Result<Vec<Value>> {
    let sql = format!(
        "SELECT id, v, amount, flag FROM {} ORDER BY id",
        target(mart)
    );
    stack.clickhouse()?.rows(&sql).await
}

async fn served_comment(stack: &Stack, mart: &Value) -> anyhow::Result<Value> {
    let sql = format!(
        "SELECT comment FROM system.tables WHERE database = '{}' AND name = '{}'",
        mart["target_database"].as_str().unwrap_or_default(),
        mart["target_table"].as_str().unwrap_or_default()
    );
    let rows = stack.clickhouse()?.rows(&sql).await?;
    let text = rows[0]["comment"].as_str().unwrap_or_default().to_string();
    Ok(serde_json::from_str(&text)?)
}

// covers("AC-SERVE-02")
#[tokio::test]
async fn a_mart_equals_its_snapshot_and_changes_only_on_refresh() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let lake = lake_table(&stack).await.unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let mart = served_mart(&stack, &lake).await.unwrap();
    let first = mart["snapshot_id"].as_i64().unwrap();

    let served = served_rows(&stack, &mart).await.unwrap();
    assert_eq!(served.len(), 3);
    assert_eq!(served, lake_rows(&stack, &lake, first).unwrap());
    let comment = served_comment(&stack, &mart).await.unwrap();
    assert_eq!(
        comment,
        json!({"source_table_id": mart["source_table_id"], "snapshot_id": first})
    );

    // A later lake commit leaves the mart alone...
    stack
        .worker(&lake.sb.catalog, OWNER)
        .unwrap()
        .sql(&format!(
            "INSERT INTO {} VALUES (4, 'd', 4.5, true)",
            lake.table
        ))
        .run()
        .unwrap()
        .expect_ok();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(served_rows(&stack, &mart).await.unwrap(), served);

    // ...until the next refresh copies the new snapshot.
    let id = mart["id"].as_str().unwrap();
    let refreshed = stack.user(OWNER).refresh_mart(id).await.unwrap();
    let second = refreshed["snapshot_id"].as_i64().unwrap();
    assert_ne!(second, first);
    wait_copy(&stack, &refreshed).await.unwrap();
    let served = served_rows(&stack, &refreshed).await.unwrap();
    assert_eq!(served.len(), 4);
    assert_eq!(served, lake_rows(&stack, &lake, second).unwrap());
    let comment = served_comment(&stack, &refreshed).await.unwrap();
    assert_eq!(comment["snapshot_id"], json!(second));
}

/// Every credential of the serving engine the data plane holds.
fn serving_credentials(stack: &Stack, mart: &Value) -> anyhow::Result<Vec<String>> {
    let database = mart["target_database"].as_str().unwrap_or_default();
    let reader = format!("{database}_ro");
    let file = serving_secret_dir()?.join(&reader);
    let reader_password = std::fs::read_to_string(&file)?;
    let admin_password = stack.storage.env.clickhouse_password()?;
    Ok(vec![reader_password.trim().to_string(), admin_password])
}

async fn token_of(stack: &Stack, user: &str) -> anyhow::Result<String> {
    let token = stack.user(user).data_token().await?;
    assert_eq!(token["gateway_url"], json!(stack.gateway()?));
    Ok(token["token"].as_str().unwrap_or_default().to_string())
}

// covers("AC-SERVE-01")
#[tokio::test]
async fn the_gateway_serves_only_selectable_marts_and_never_a_credential() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let lake = lake_table(&stack).await.unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let mart = served_mart(&stack, &lake).await.unwrap();
    let gateway = stack.gateway().unwrap();
    let name = mart["target_table"].as_str().unwrap();
    let sql = format!("SELECT id, v FROM {name} ORDER BY id");
    let mut bodies = Vec::new();

    let owner = token_of(&stack, OWNER).await.unwrap();
    let (status, body) = query(&gateway, &owner, &sql).await.unwrap();
    assert_eq!(status, 200, "{body}");
    let rows = json_body(&body)["rows"].clone();
    assert_eq!(rows, json!([[1, "a"], [2, null], [3, "c"]]));
    bodies.push(body);

    let reader = token_of(&stack, READER).await.unwrap();
    let (status, body) = query(&gateway, &reader, &sql).await.unwrap();
    assert_eq!(status, 403, "{body}");
    assert_eq!(json_body(&body)["error_code"], json!("PERMISSION_DENIED"));
    bodies.push(body);

    // Granting SELECT on the source table is what opens the mart.
    let privileges = ["USE CATALOG", "USE SCHEMA", "SELECT"];
    stack
        .admin()
        .grant("catalog", &lake.sb.catalog, READER, &privileges)
        .await
        .unwrap();
    let (status, body) = query(&gateway, &reader, &sql).await.unwrap();
    assert_eq!(status, 200, "{body}");
    bodies.push(body);

    for (sql, expected) in [
        (format!("DROP TABLE {name}"), 400),
        ("SELECT * FROM system.users".to_string(), 403),
        (format!("SELECT * FROM {name}"), 401),
    ] {
        let token = if expected == 401 {
            "dev:e2e_mart_owner"
        } else {
            owner.as_str()
        };
        let (status, body) = query(&gateway, token, &sql).await.unwrap();
        assert_eq!(status, expected, "{sql}: {body}");
        bodies.push(body);
    }
    for credential in serving_credentials(&stack, &mart).unwrap() {
        for body in &bodies {
            assert!(
                !body.contains(&credential),
                "AC-SERVE-01: credential in {body}"
            );
        }
    }
}
