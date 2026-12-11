//! Phase-3 exit criteria for operational Postgres (ADR-014): a synced table
//! is the lake table at one snapshot, and a change feed brings Postgres
//! inserts, updates and deletes into the lake exactly once in effect, also
//! across a crash between the lake commit and the slot advance.

use lake_e2e::clients::oltp::OltpDb;
use lake_e2e::harness::{AgentProcess, Sandbox, Stack, exclusive, unique};
use serde_json::{Value, json};
use std::time::Duration;

const OWNER: &str = "e2e_oltp_owner";
const WAIT: Duration = Duration::from_secs(180);

async fn wait_ok(stack: &Stack, job_id: &Value) -> anyhow::Result<Value> {
    let id = job_id.as_str().unwrap_or_default();
    let job = stack.user(OWNER).wait_job_done(id, WAIT).await?;
    anyhow::ensure!(job["status"] == json!("succeeded"), "job: {job}");
    Ok(job)
}

/// A provisioned instance; returns its Postgres database name.
async fn instance(stack: &Stack) -> anyhow::Result<(String, String)> {
    let api = stack.user(OWNER);
    let name = unique("db");
    let created = api.create_instance(&name).await?;
    wait_ok(stack, &created["last_job_id"]).await?;
    let got = api.get_instance(&name).await?;
    anyhow::ensure!(got["state"] == json!("AVAILABLE"), "{got}");
    Ok((
        name,
        got["database"].as_str().unwrap_or_default().to_string(),
    ))
}

fn lake(stack: &Stack, sb: &Sandbox, sql: &[String]) -> anyhow::Result<Vec<Value>> {
    let mut w = stack.worker(&sb.catalog, OWNER)?;
    for s in sql {
        w = w.sql(s);
    }
    let out = w.run()?.expect_ok();
    Ok(out.rows(sql.len() - 1).into_iter().cloned().collect())
}

/// A JSON cell as Postgres prints it as text.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

fn as_text(rows: &[Value], cols: &[&str]) -> Vec<Vec<Option<String>>> {
    rows.iter()
        .map(|r| cols.iter().map(|c| text(&r[*c])).collect())
        .collect()
}

const SELECT_SYNCED: &str =
    "SELECT id::text, v, amount::text, flag::text FROM app.orders ORDER BY id";

/// A lake table of three rows; returns its name and `lake.<schema>.<name>`.
fn orders(stack: &Stack, sb: &Sandbox) -> anyhow::Result<(String, String)> {
    let name = unique("orders");
    let table = format!("lake.{}.{name}", sb.schema);
    lake(
        stack,
        sb,
        &[
            format!("CREATE TABLE {table} (id INTEGER, v VARCHAR, amount DOUBLE, flag BOOLEAN)"),
            format!(
                "INSERT INTO {table} VALUES (1, 'a', 1.5, true), (2, NULL, NULL, false), (3, 'c', -2.25, NULL)"
            ),
        ],
    )?;
    Ok((name, table))
}

// covers("AC-OLTP-01")
#[tokio::test]
async fn a_synced_table_is_the_lake_at_its_snapshot_until_a_refresh() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let sb = stack.sandbox(OWNER, &[]).await.unwrap();
    let (name, table) = orders(&stack, &sb).unwrap();
    let _agent = AgentProcess::start("agent-1").unwrap();
    let (instance, database) = instance(&stack).await.unwrap();
    let api = stack.user(OWNER);
    let source = format!("{}.{}.{name}", sb.catalog, sb.schema);
    let (status, synced) = api
        .create_synced_table(&instance, &source, "app.orders", "TRIGGERED")
        .await
        .unwrap();
    assert_eq!(status, 202, "{synced}");
    wait_ok(&stack, &synced["last_job_id"]).await.unwrap();
    let first = synced["snapshot_id"].as_i64().unwrap();
    let cols = ["id", "v", "amount", "flag"];
    let at = |snap: i64| {
        format!("SELECT id, v, amount, flag FROM {table} AT (VERSION => {snap}) ORDER BY id")
    };

    let mut pg = OltpDb::connect(&stack.storage.env, &database)
        .await
        .unwrap();
    let copied = pg.text_rows(SELECT_SYNCED).await.unwrap();
    assert_eq!(copied.len(), 3);
    assert_eq!(
        copied,
        as_text(&lake(&stack, &sb, &[at(first)]).unwrap(), &cols)
    );
    assert_eq!(
        pg.comment("app.orders").await.unwrap(),
        json!({"source_table_id": synced["source_table_id"], "snapshot_id": first})
    );

    // A later lake commit does not reach Postgres...
    lake(
        &stack,
        &sb,
        &[format!("INSERT INTO {table} VALUES (4, 'd', 4.5, true)")],
    )
    .unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(pg.text_rows(SELECT_SYNCED).await.unwrap(), copied);

    // ...until the next triggered refresh copies the new snapshot.
    let id = synced["id"].as_str().unwrap();
    let refreshed = api.refresh_synced_table(id).await.unwrap();
    let second = refreshed["snapshot_id"].as_i64().unwrap();
    assert_ne!(second, first);
    wait_ok(&stack, &refreshed["last_job_id"]).await.unwrap();
    let copied = pg.text_rows(SELECT_SYNCED).await.unwrap();
    assert_eq!(copied.len(), 4);
    assert_eq!(
        copied,
        as_text(&lake(&stack, &sb, &[at(second)]).unwrap(), &cols)
    );
    assert_eq!(
        pg.comment("app.orders").await.unwrap()["snapshot_id"],
        json!(second)
    );
}

struct Feed {
    sb: Sandbox,
    /// `lake.<schema>.<table>` for the worker.
    table: String,
    id: String,
    pg: OltpDb,
}

impl Feed {
    fn lake_rows(&self, stack: &Stack) -> anyhow::Result<Vec<Vec<Option<String>>>> {
        let sql = format!("SELECT id, v FROM {} ORDER BY id", self.table);
        Ok(as_text(&lake(stack, &self.sb, &[sql])?, &["id", "v"]))
    }

    fn lake_lsn(&self, stack: &Stack) -> anyhow::Result<Value> {
        let sql = format!(
            "SELECT value FROM iceberg_table_properties('{}') WHERE key = 'noddle.change-feed.lsn'",
            self.table
        );
        let rows = lake(stack, &self.sb, &[sql])?;
        Ok(rows.first().map_or(Value::Null, |r| r["value"].clone()))
    }

    async fn refresh(&self, stack: &Stack) -> anyhow::Result<Value> {
        let feed = stack.user(OWNER).refresh_change_feed(&self.id).await?;
        Ok(feed["last_job_id"].clone())
    }
}

/// An empty lake table fed from `public.src` (id primary key, v text).
async fn feed(stack: &Stack) -> anyhow::Result<Feed> {
    let sb = stack.sandbox(OWNER, &[]).await?;
    let name = unique("fed");
    let table = format!("lake.{}.{name}", sb.schema);
    lake(
        stack,
        &sb,
        &[format!("CREATE TABLE {table} (id INTEGER, v VARCHAR)")],
    )?;
    let (instance, database) = instance(stack).await?;
    let mut pg = OltpDb::connect(&stack.storage.env, &database).await?;
    pg.exec("CREATE TABLE public.src (id integer PRIMARY KEY, v text)")
        .await?;
    let target = format!("{}.{}.{name}", sb.catalog, sb.schema);
    let created = stack
        .user(OWNER)
        .create_change_feed(&instance, "src", &target)
        .await?;
    // The first run creates the publication and the slot; WAL from here on is fed.
    wait_ok(stack, &created["last_job_id"]).await?;
    Ok(Feed {
        sb,
        table,
        id: created["id"].as_str().unwrap_or_default().to_string(),
        pg,
    })
}

fn row(id: &str, v: &str) -> Vec<Option<String>> {
    vec![Some(id.into()), Some(v.into())]
}

/// Feeds one more transaction through an agent that dies between the lake
/// commit and the slot advance; returns the job (pending again) and the
/// LSN the lake committed.
async fn crash_after_lake_commit(stack: &Stack, f: &mut Feed) -> anyhow::Result<(Value, Value)> {
    f.pg.exec("BEGIN; INSERT INTO src VALUES (5, 'e'); DELETE FROM src WHERE id = 1; COMMIT")
        .await?;
    let fault = [("LAKE_AGENT_TEST_FAULT", "exit_after_lake_commit")];
    let faulty = AgentProcess::start_with("agent-1", &fault)?;
    let job_id = f.refresh(stack).await?;
    let id = job_id.as_str().unwrap_or_default();
    // The lake commit lands, the agent dies, the lease expires and the job waits again.
    stack
        .user(OWNER)
        .wait_job(id, WAIT, |j| {
            j["status"] == json!("pending") && j["attempt"] == json!(1)
        })
        .await?;
    anyhow::ensure!(faulty.log().contains("test fault"), "{}", faulty.log());
    let crashed = vec![row("2", "b2"), row("4", "d2"), row("5", "e")];
    anyhow::ensure!(
        f.lake_rows(stack)? == crashed,
        "the lake commit before the crash"
    );
    Ok((job_id, f.lake_lsn(stack)?))
}

// covers("AC-OLTP-02")
#[tokio::test]
async fn a_change_feed_applies_each_transaction_once_also_after_a_crash() {
    let _serial = exclusive().await;
    let stack = Stack::up().unwrap();
    let mut agent = AgentProcess::start("agent-1").unwrap();
    let mut f = feed(&stack).await.unwrap();
    for sql in [
        "INSERT INTO src VALUES (1, 'a'), (2, 'b'), (3, 'c')",
        "UPDATE src SET v = 'b2' WHERE id = 2",
        "DELETE FROM src WHERE id = 3",
        "BEGIN; INSERT INTO src VALUES (4, 'd'); UPDATE src SET v = 'd2' WHERE id = 4; COMMIT",
    ] {
        f.pg.exec(sql).await.unwrap();
    }
    let job = wait_ok(&stack, &f.refresh(&stack).await.unwrap())
        .await
        .unwrap();
    assert_eq!(job["result"]["applied_transactions"], json!(4), "{job}");
    let expected = vec![row("1", "a"), row("2", "b2"), row("4", "d2")];
    assert_eq!(f.lake_rows(&stack).unwrap(), expected);
    assert_eq!(f.lake_lsn(&stack).unwrap(), job["result"]["lsn"]);

    agent.kill();
    let (job_id, lsn) = crash_after_lake_commit(&stack, &mut f).await.unwrap();
    let crashed = vec![row("2", "b2"), row("4", "d2"), row("5", "e")];
    let api = stack.user(OWNER);

    // The replay finds the transaction already in the lake and only advances the slot.
    let _agent = AgentProcess::start("agent-2").unwrap();
    let job = wait_ok(&stack, &job_id).await.unwrap();
    assert_eq!(job["attempt"], json!(2), "{job}");
    assert_eq!(job["result"]["applied_transactions"], json!(0), "{job}");
    assert_eq!(job["result"]["skipped_transactions"], json!(1), "{job}");
    assert_eq!(
        f.lake_rows(&stack).unwrap(),
        crashed,
        "the replay leaves the same table"
    );
    assert_eq!(f.lake_lsn(&stack).unwrap(), lsn);

    // Nothing is fed twice afterwards either.
    let job = wait_ok(&stack, &f.refresh(&stack).await.unwrap())
        .await
        .unwrap();
    assert_eq!(job["result"]["applied_transactions"], json!(0), "{job}");
    assert_eq!(job["result"]["skipped_transactions"], json!(0), "{job}");
    assert_eq!(f.lake_rows(&stack).unwrap(), crashed);
    let feed = api.get_change_feed(&f.id).await.unwrap();
    assert_eq!(feed["applied_lsn"], lsn);
}
