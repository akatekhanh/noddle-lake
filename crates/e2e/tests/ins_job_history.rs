//! AC-INS-01 for job statements, end to end in this binary's mode: a sql
//! job an agent runs reaches system.query.history in the data plane's lake
//! with its text (from the agent's statement log, cued by the control
//! plane's M1 entry), while the control plane's listQueryHistory entry for
//! it carries the statement kind and no text.

use anyhow::{Context, Result, ensure};
use lake_e2e::harness::metastore::use_system_export;
use lake_e2e::harness::system::{CATALOG, row_count, wait_exported_after};
use lake_e2e::harness::{AgentProcess, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const HISTORY: &str = "query.history";
const JOB_WAIT: Duration = Duration::from_secs(180);
const ROW_WAIT: Duration = Duration::from_secs(600);

/// The reader may SELECT system.query.history.
async fn grant_history(stack: &Stack, reader: &str) -> Result<()> {
    let admin = stack.admin();
    admin
        .grant("catalog", CATALOG, reader, &["USE CATALOG"])
        .await?;
    admin
        .grant(
            "schema",
            &format!("{CATALOG}.query"),
            reader,
            &["USE SCHEMA"],
        )
        .await?;
    admin
        .grant(
            "table",
            &format!("{CATALOG}.{HISTORY}"),
            reader,
            &["SELECT"],
        )
        .await?;
    Ok(())
}

/// Runs `sql` as `principal` in a fresh sandbox; returns the job id.
async fn run_job(
    stack: &Stack,
    principal: &str,
    sql_of: impl Fn(&str) -> String,
) -> Result<(String, String)> {
    let sb = stack.sandbox(principal, &[]).await?;
    let sql = sql_of(&format!("lake.{}.{}", sb.schema, unique("t")));
    let api = stack.user(principal);
    let job = api.submit_sql_job(&sb.catalog, &sql, 1).await?;
    let id = job["id"].as_str().context("job id")?.to_string();
    let done = api.wait_job_done(&id, JOB_WAIT).await?;
    ensure!(done["status"] == json!("succeeded"), "{done}");
    Ok((id, sql))
}

/// The control plane's entry of `id` (listQueryHistory as its principal).
async fn m1_entry(stack: &Stack, principal: &str, id: &str) -> Result<Value> {
    let path = format!("/1.0/lake/query-history?principal={principal}");
    let page = stack.user(principal).get_ok(&path).await?;
    page["entries"]
        .as_array()
        .and_then(|e| e.iter().find(|e| e["statement_id"] == json!(id)))
        .cloned()
        .with_context(|| format!("no entry for job {id} in {page}"))
}

// covers("AC-INS-01")
#[tokio::test]
async fn a_sql_job_reaches_query_history_with_its_text_and_the_control_plane_keeps_m1() {
    let _serial = exclusive().await;
    use_system_export().unwrap();
    let stack = Stack::up().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let principal = unique("e2e_hist_actor");
    let (id, sql) = run_job(&stack, &principal, |t| {
        format!("CREATE TABLE {t} (marker_text VARCHAR)")
    })
    .await
    .unwrap();
    let entry = m1_entry(&stack, &principal, &id).await.unwrap();
    assert_eq!(entry["statement_kind"], "CREATE TABLE", "{entry}");
    assert_eq!(entry["source"], "job", "{entry}");
    assert!(
        !entry.to_string().contains("marker_text"),
        "M1 only: {entry}"
    );

    wait_exported_after(&stack, &[HISTORY], 0).await.unwrap();
    let reader = unique("e2e_hist_reader");
    grant_history(&stack, &reader).await.unwrap();
    let text = sql.replace('\'', "''");
    let query = format!(
        "SELECT statement_id FROM lake.{HISTORY} WHERE statement_id = '{id}' \
         AND statement_text = '{text}' AND statement_kind = 'CREATE TABLE' AND status = 'succeeded'"
    );
    let deadline = Instant::now() + ROW_WAIT;
    loop {
        let n = row_count(&stack, &reader, &query).await;
        if matches!(n, Ok(1)) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "job {id} not in {HISTORY}: {n:?}"
        );
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}
