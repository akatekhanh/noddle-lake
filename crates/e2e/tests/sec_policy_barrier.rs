//! Security regression (R-04, P-AUTHZ-01): a governed mart's row filter is
//! a barrier. A hidden row never reaches a caller's predicate, so a
//! predicate that raises an error on it tells the caller nothing: every
//! query shape answers the same whether the probed value is on a hidden row
//! or nowhere at all. A mart named on the right of IN is refused, and the
//! workspace's reader user cannot switch the barrier settings off.

use lake_e2e::clients::gateway::query;
use lake_e2e::harness::keys::serving_secret_dir;
use lake_e2e::harness::{AgentProcess, Stack, exclusive, unique};
use serde_json::json;
use std::time::Duration;

const OWNER: &str = "e2e_bar_owner";
const ANALYST: &str = "e2e_bar_analyst";
/// The salary of the one row the row filter hides.
const HIDDEN: i64 = 500;
/// A salary no row has.
const ABSENT: i64 = 999;

struct Governed {
    /// The mart's table name in the workspace database.
    mart: String,
    /// The workspace database.
    database: String,
}

/// A mart of three rows, one of which (`us`, salary 500) the row filter
/// hides from everyone; the analyst may read it.
async fn governed_mart(stack: &Stack) -> anyhow::Result<Governed> {
    let sb = stack.sandbox(OWNER, &[]).await?;
    let name = unique("payroll");
    let table = format!("lake.{}.{name}", sb.schema);
    stack
        .worker(&sb.catalog, OWNER)?
        .sql(&format!(
            "CREATE TABLE {table} (id INTEGER, region VARCHAR, salary INTEGER)"
        ))
        .sql(&format!(
            "INSERT INTO {table} VALUES (1, 'eu', 10), (2, 'us', {HIDDEN}), (3, 'eu', 20)"
        ))
        .run()?
        .expect_ok();
    let full_name = format!("{}.{}.{name}", sb.catalog, sb.schema);
    let owner = stack.user(OWNER);
    let mart = owner.create_mart(&unique("mart"), &full_name).await?;
    let job_id = mart["last_job_id"].as_str().unwrap_or_default();
    let job = owner
        .wait_job_done(job_id, Duration::from_secs(180))
        .await?;
    anyhow::ensure!(job["status"] == json!("succeeded"), "serve copy: {job}");
    let privileges = ["USE CATALOG", "USE SCHEMA", "SELECT"];
    stack
        .admin()
        .grant("catalog", &sb.catalog, ANALYST, &privileges)
        .await?;
    owner.set_row_filter(&full_name, "region = 'eu'").await?;
    let text = |key: &str| mart[key].as_str().unwrap_or_default().to_string();
    Ok(Governed {
        mart: text("target_table"),
        database: text("target_database"),
    })
}

/// Queries that raise an error when a row with `salary = v` reaches the
/// caller's predicate: WHERE, SELECT, HAVING, ORDER BY, JOIN ON, CTEs and
/// subqueries.
fn probes(m: &str, v: i64) -> Vec<String> {
    let hit = format!("throwIf(coalesce(salary, 0) = {v}) = 0");
    vec![
        format!("SELECT toInt32(count()) FROM {m} WHERE {hit}"),
        format!(
            "SELECT toInt32(count()) FROM {m} WHERE intDiv(1, toInt64(coalesce(salary, 0)) - {v}) > -10"
        ),
        format!("SELECT toInt32(count()) FROM {m} WHERE id > 0 AND {hit}"),
        format!("SELECT toInt32(count()) FROM {m} WHERE region = 'x' OR {hit}"),
        format!("SELECT id, throwIf(coalesce(salary, 0) = {v}) FROM {m} ORDER BY id"),
        format!(
            "SELECT region FROM {m} GROUP BY region \
             HAVING sum(throwIf(coalesce(salary, 0) = {v})) = 0"
        ),
        format!("SELECT salary FROM {m} GROUP BY salary HAVING {hit} ORDER BY salary"),
        format!("SELECT id FROM {m} ORDER BY throwIf(coalesce(salary, 0) = {v}), id"),
        format!(
            "SELECT toInt32(count()) FROM {m} AS a JOIN {m} AS b \
             ON a.id = b.id AND throwIf(coalesce(a.salary, 0) = {v}) = 0"
        ),
        format!(
            "SELECT toInt32(count()) FROM {m} AS a JOIN {m} AS b ON a.id = b.id \
             WHERE throwIf(coalesce(b.salary, 0) = {v}) = 0"
        ),
        format!("WITH x AS (SELECT * FROM {m}) SELECT toInt32(count()) FROM x WHERE {hit}"),
        format!("SELECT toInt32(count()) FROM {m} WHERE id IN (SELECT id FROM {m} WHERE {hit})"),
        format!("SELECT toInt32(count()) FROM (SELECT * FROM {m}) AS t WHERE {hit}"),
    ]
}

/// The response with the probed value written as `?`, so the answers for
/// the hidden and the absent value compare.
fn normalized(body: &str, v: i64) -> String {
    body.replace(&v.to_string(), "?")
}

// covers("AC-POL-01")
#[tokio::test]
async fn an_error_raising_predicate_reveals_nothing_about_hidden_rows() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let g = governed_mart(&stack).await.unwrap();
    let gateway = stack.gateway().unwrap();
    let token = stack.user(ANALYST).data_token().await.unwrap();
    let token = token["token"].as_str().unwrap_or_default().to_string();

    // Precondition: without the barrier, the engine pushes the caller's
    // predicate below the row filter and the hidden row raises.
    let unguarded = format!(
        "SELECT count() FROM (SELECT * FROM {}.{} WHERE region = 'eu') AS m \
         WHERE throwIf(coalesce(salary, 0) = {HIDDEN}) = 0",
        g.database, g.mart
    );
    assert!(
        stack.clickhouse().unwrap().text(&unguarded).await.is_err(),
        "the engine no longer leaks without the barrier; this test proves nothing"
    );

    let pairs = probes(&g.mart, HIDDEN)
        .into_iter()
        .zip(probes(&g.mart, ABSENT));
    for (hidden, absent) in pairs {
        let (status, body) = query(&gateway, &token, &hidden).await.unwrap();
        let (control_status, control) = query(&gateway, &token, &absent).await.unwrap();
        assert_eq!(status, 200, "{hidden}: {body}");
        assert_eq!(control_status, 200, "{absent}: {control}");
        assert_eq!(
            normalized(&body, HIDDEN),
            normalized(&control, ABSENT),
            "{hidden}"
        );
    }

    // PREWHERE cannot reach under the rewrite either: same answer for both.
    let prewhere = |v: i64| {
        format!(
            "SELECT toInt32(count()) FROM {} PREWHERE throwIf(coalesce(salary, 0) = {v}) = 0",
            g.mart
        )
    };
    let (status, body) = query(&gateway, &token, &prewhere(HIDDEN)).await.unwrap();
    let (control_status, control) = query(&gateway, &token, &prewhere(ABSENT)).await.unwrap();
    assert_eq!(status, control_status, "{body} / {control}");
    assert_eq!(normalized(&body, HIDDEN), normalized(&control, ABSENT));

    // The same mart's reader user, so the same serve copy (one agent).
    assert_reader_cannot_turn_the_barrier_off(&stack, &g)
        .await
        .unwrap();
}

// covers("AC-POL-01")
#[tokio::test]
async fn a_mart_named_on_the_right_of_in_is_refused() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let g = governed_mart(&stack).await.unwrap();
    let gateway = stack.gateway().unwrap();
    let token = stack.user(ANALYST).data_token().await.unwrap();
    let token = token["token"].as_str().unwrap_or_default().to_string();
    let m = &g.mart;
    let db = &g.database;
    for sql in [
        format!("SELECT (2, 'us', {HIDDEN}) IN ({m})"),
        format!("SELECT (2, 'us', {HIDDEN}) IN ({db}.{m})"),
        format!("SELECT toInt32(count()) FROM {m} WHERE (id, region, salary) IN (({m}))"),
        format!("SELECT notIn((2, 'us', {HIDDEN}), {m})"),
        format!("SELECT toInt32(count()) FROM {m} WHERE sleepEachRow(1) = 0"),
    ] {
        let (status, body) = query(&gateway, &token, &sql).await.unwrap();
        assert_eq!(status, 400, "{sql}: {body}");
    }
}

/// POSTs `sql` to ClickHouse as the workspace reader with `params`.
async fn as_reader(
    stack: &Stack,
    g: &Governed,
    sql: &str,
    params: &[(&str, &str)],
) -> anyhow::Result<(u16, String)> {
    let reader = format!("{}_ro", g.database);
    let password = std::fs::read_to_string(serving_secret_dir()?.join(&reader))?;
    let response = reqwest::Client::new()
        .post(stack.storage.env.clickhouse_url())
        .query(params)
        .header("X-ClickHouse-User", &reader)
        .header("X-ClickHouse-Key", password.trim())
        .body(sql.to_string())
        .send()
        .await?;
    Ok((response.status().as_u16(), response.text().await?))
}

/// The workspace reader accepts the gateway's barrier values and refuses
/// any other, in the URL or in the query.
async fn assert_reader_cannot_turn_the_barrier_off(
    stack: &Stack,
    g: &Governed,
) -> anyhow::Result<()> {
    let count = format!("SELECT count() FROM {}.{}", g.database, g.mart);
    let (status, body) = as_reader(stack, g, &count, &[]).await?;
    assert_eq!(status, 200, "{body}");
    // The gateway's own values are accepted...
    let same = [
        ("enable_optimize_predicate_expression", "0"),
        ("query_plan_filter_push_down", "0"),
        ("optimize_move_to_prewhere", "0"),
        ("short_circuit_function_evaluation", "force_enable"),
    ];
    let (status, body) = as_reader(stack, g, &count, &same).await?;
    assert_eq!(status, 200, "{body}");
    // ...any other value is a constraint violation, in the URL or the query.
    let changes = [
        ("enable_optimize_predicate_expression", "1"),
        ("query_plan_filter_push_down", "1"),
        ("optimize_move_to_prewhere", "1"),
        ("short_circuit_function_evaluation", "disable"),
    ];
    for change in changes {
        let (status, body) = as_reader(stack, g, &count, &[change]).await?;
        assert_ne!(status, 200, "{change:?}");
        assert!(body.contains("should not be changed"), "{change:?}: {body}");
    }
    let inline = format!("{count} SETTINGS optimize_move_to_prewhere = 1");
    let (status, body) = as_reader(stack, g, &inline, &[]).await?;
    assert_ne!(status, 200);
    assert!(body.contains("should not be changed"), "{body}");
    Ok(())
}
