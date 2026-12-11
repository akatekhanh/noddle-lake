//! Phase-3 exit criteria for row filters and column masks: one mart, one
//! filter and one mask on its source table, two principals. The gateway
//! rewrites every reference to the mart (plain, joined, in a CTE, in a
//! subquery) so each caller sees only the rows and values the policies give
//! them, and a removed policy stops applying on the next query.

use lake_e2e::clients::gateway::{json_body, query};
use lake_e2e::harness::{AgentProcess, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::Duration;

const OWNER: &str = "e2e_pol_owner";
const ANALYST: &str = "e2e_pol_analyst";
const AUDITOR: &str = "e2e_pol_auditor";

struct Governed {
    /// `catalog.schema.table` of the source table.
    full_name: String,
    /// The mart's table name in the workspace database.
    mart: String,
    /// The group whose members are exempt.
    auditors: String,
}

/// The source table, its mart (copied before any policy exists, so the
/// owner's serve copy is not restricted), and read access for both callers.
async fn governed_mart(stack: &Stack) -> anyhow::Result<Governed> {
    let sb = stack.sandbox(OWNER, &[]).await?;
    let name = unique("customers");
    let table = format!("lake.{}.{name}", sb.schema);
    stack
        .worker(&sb.catalog, OWNER)?
        .sql(&format!(
            "CREATE TABLE {table} (id INTEGER, region VARCHAR, email VARCHAR, amount DOUBLE)"
        ))
        .sql(&format!(
            "INSERT INTO {table} VALUES (1, 'eu', 'a@x', 10.0), (2, 'us', 'b@x', 20.0), \
             (3, 'apac', 'c@x', 30.0), (4, 'us', 'd@x', 40.0)"
        ))
        .run()?
        .expect_ok();
    let full_name = format!("{}.{}.{name}", sb.catalog, sb.schema);
    let api = stack.user(OWNER);
    let mart = api.create_mart(&unique("mart"), &full_name).await?;
    let job_id = mart["last_job_id"].as_str().unwrap_or_default();
    let job = api.wait_job_done(job_id, Duration::from_secs(180)).await?;
    anyhow::ensure!(job["status"] == json!("succeeded"), "serve copy: {job}");
    let privileges = ["USE CATALOG", "USE SCHEMA", "SELECT"];
    for reader in [ANALYST, AUDITOR] {
        stack
            .admin()
            .grant("catalog", &sb.catalog, reader, &privileges)
            .await?;
    }
    let auditors = unique("auditors");
    stack.admin().create_group(&auditors, &[AUDITOR]).await?;
    Ok(Governed {
        full_name,
        mart: mart["target_table"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        auditors,
    })
}

/// Row filter: auditors see everything, everyone sees eu, the analyst also
/// sees apac. Mask: only auditors see emails.
async fn set_policies(stack: &Stack, g: &Governed) -> anyhow::Result<()> {
    let owner = stack.user(OWNER);
    let filter = format!(
        "is_account_group_member('{}') OR region = 'eu' \
         OR (region = 'apac' AND current_user() = '{ANALYST}')",
        g.auditors
    );
    owner.set_row_filter(&g.full_name, &filter).await?;
    let mask = format!(
        "CASE WHEN is_account_group_member('{}') THEN email ELSE '***' END",
        g.auditors
    );
    owner.set_column_mask(&g.full_name, "email", &mask).await?;
    Ok(())
}

struct Caller {
    gateway: String,
    token: String,
}

impl Caller {
    async fn new(stack: &Stack, user: &str) -> anyhow::Result<Self> {
        let token = stack.user(user).data_token().await?;
        Ok(Self {
            gateway: stack.gateway()?,
            token: token["token"].as_str().unwrap_or_default().to_string(),
        })
    }

    /// The rows of a query that must succeed.
    async fn rows(&self, sql: &str) -> anyhow::Result<Value> {
        let (status, body) = query(&self.gateway, &self.token, sql).await?;
        anyhow::ensure!(status == 200, "{sql}: HTTP {status} {body}");
        Ok(json_body(&body)["rows"].clone())
    }
}

/// Every query of the scenario, with what the analyst and the auditor see.
fn scenario(m: &str) -> Vec<(String, Value, Value)> {
    vec![
        (
            format!("SELECT id, region, email FROM {m} ORDER BY id"),
            json!([[1, "eu", "***"], [3, "apac", "***"]]),
            json!([
                [1, "eu", "a@x"],
                [2, "us", "b@x"],
                [3, "apac", "c@x"],
                [4, "us", "d@x"]
            ]),
        ),
        (
            format!(
                "SELECT a.id, b.email FROM {m} AS a JOIN {m} AS b ON a.id = b.id ORDER BY a.id"
            ),
            json!([[1, "***"], [3, "***"]]),
            json!([[1, "a@x"], [2, "b@x"], [3, "c@x"], [4, "d@x"]]),
        ),
        (
            format!(
                "WITH x AS (SELECT region, amount FROM {m}) \
                 SELECT toInt32(count()) AS n, toInt32(sum(amount)) AS total FROM x"
            ),
            json!([[2, 40]]),
            json!([[4, 100]]),
        ),
        (
            format!(
                "SELECT id FROM {m} WHERE id IN (SELECT id FROM {m} WHERE region = 'us') ORDER BY id"
            ),
            json!([]),
            json!([[2], [4]]),
        ),
        (
            format!("SELECT toInt32(count()) FROM {m} WHERE email = 'a@x'"),
            json!([[0]]),
            json!([[1]]),
        ),
        (
            format!(
                "SELECT email, toInt32(count()) AS n FROM {m} GROUP BY email ORDER BY email LIMIT 2"
            ),
            json!([["***", 2]]),
            json!([["a@x", 1], ["b@x", 1]]),
        ),
    ]
}

// covers("AC-POL-01")
// covers("AC-POL-02")
#[tokio::test]
async fn each_caller_sees_only_their_rows_and_values_in_every_query_shape() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let g = governed_mart(&stack).await.unwrap();
    let analyst = Caller::new(&stack, ANALYST).await.unwrap();
    let auditor = Caller::new(&stack, AUDITOR).await.unwrap();
    let all = format!("SELECT id FROM {} ORDER BY id", g.mart);
    assert_eq!(
        analyst.rows(&all).await.unwrap(),
        json!([[1], [2], [3], [4]])
    );

    set_policies(&stack, &g).await.unwrap();
    for (sql, for_analyst, for_auditor) in scenario(&g.mart) {
        assert_eq!(
            analyst.rows(&sql).await.unwrap(),
            for_analyst,
            "analyst: {sql}"
        );
        assert_eq!(
            auditor.rows(&sql).await.unwrap(),
            for_auditor,
            "auditor: {sql}"
        );
    }
}

// covers("AC-POL-04")
#[tokio::test]
async fn a_removed_policy_stops_applying_on_the_next_query() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let g = governed_mart(&stack).await.unwrap();
    set_policies(&stack, &g).await.unwrap();
    let analyst = Caller::new(&stack, ANALYST).await.unwrap();
    let sql = format!("SELECT id, email FROM {} ORDER BY id", g.mart);
    assert_eq!(
        analyst.rows(&sql).await.unwrap(),
        json!([[1, "***"], [3, "***"]])
    );

    let owner = stack.user(OWNER);
    owner
        .remove_column_mask(&g.full_name, "email")
        .await
        .unwrap();
    assert_eq!(
        analyst.rows(&sql).await.unwrap(),
        json!([[1, "a@x"], [3, "c@x"]])
    );
    owner.remove_row_filter(&g.full_name).await.unwrap();
    let all = json!([[1, "a@x"], [2, "b@x"], [3, "c@x"], [4, "d@x"]]);
    assert_eq!(analyst.rows(&sql).await.unwrap(), all);

    // A shadowing CTE is refused rather than silently rewritten.
    let shadow = format!(
        "WITH {m} AS (SELECT 1 AS id) SELECT id FROM {m}",
        m = g.mart
    );
    let (status, body) = query(&analyst.gateway, &analyst.token, &shadow)
        .await
        .unwrap();
    assert_eq!(status, 400, "{body}");
}
