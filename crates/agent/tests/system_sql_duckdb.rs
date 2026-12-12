//! The system-export rendering (`domain::system`) run on a real, in-memory
//! DuckDB of the version the worker bundles: the statements parse, every
//! hostile string comes back byte for byte, timestamps land in UTC, and a
//! replayed batch changes nothing; a table an older export created gains
//! the columns added since. The same evolution then runs on the dev stack's
//! Iceberg REST catalog (skipped when the stack is not reachable).

// Test helpers outside #[test] functions unwrap too.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use lake_agent::domain::system::{SystemBatch, SystemColumn, SystemExport};
use serde_json::{Value, json};

fn export(rows: &Value) -> SystemExport {
    let column = |name: &str, kind: &str| SystemColumn {
        name: name.into(),
        column_type: kind.into(),
    };
    SystemExport {
        table: "access.audit".into(),
        columns: vec![
            column("event_id", "string"),
            column("event_time", "timestamp"),
            column("internal", "boolean"),
            column("status_code", "int"),
            column("seq", "long"),
            column("request_params", "string"),
        ],
        key_columns: vec!["event_id".into()],
        rows_json: rows.to_string(),
    }
}

fn hostile() -> Vec<String> {
    vec![
        "'); DROP TABLE lake.access.audit; --".into(),
        "back\\slash \\' \\\\ and ''doubled''".into(),
        "unicode \u{00e9}\u{4e2d}\u{1f600} \u{202e}rtl\u{2028}".into(),
        "multi\nline\r\n\t$$dollar$$ \"double\" /* c */".into(),
        "x'".repeat(50_000),
    ]
}

fn rows(params: &[String]) -> Value {
    let rows: Vec<Value> = params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            json!({
                "event_id": format!("e{i}"),
                "event_time": "2026-12-11T12:30:00.25+02:00",
                "internal": i % 2 == 0,
                "status_code": 200 + i,
                "seq": i64::MAX - i as i64,
                "request_params": p,
            })
        })
        .collect();
    Value::Array(rows)
}

/// Rows changed by each statement.
fn apply(conn: &duckdb::Connection, batch: &SystemBatch) -> duckdb::Result<Vec<usize>> {
    batch
        .statements("lake")
        .iter()
        .map(|sql| conn.execute(sql, []))
        .collect()
}

type Rows = Vec<Vec<Option<String>>>;

fn read(conn: &duckdb::Connection) -> duckdb::Result<Rows> {
    let mut stmt = conn.prepare(
        "SELECT event_id, CAST(event_time AS VARCHAR), CAST(internal AS VARCHAR), \
         CAST(status_code AS VARCHAR), CAST(seq AS VARCHAR), request_params \
         FROM lake.access.audit ORDER BY event_id",
    )?;
    stmt.query_map([], |row| {
        (0..6)
            .map(|i| row.get::<_, Option<String>>(i))
            .collect::<Result<Vec<_>, _>>()
    })?
    .collect()
}

#[test]
fn duckdb_runs_the_rendered_merge_and_a_replay_changes_nothing() {
    let conn = duckdb::Connection::open_in_memory().unwrap();
    conn.execute_batch("ATTACH ':memory:' AS lake").unwrap();
    let params = hostile();
    let batch = SystemBatch::parse(&export(&rows(&params))).unwrap();
    let first = apply(&conn, &batch).unwrap();
    assert_eq!(first.last(), Some(&params.len()), "every row inserted");
    let table = read(&conn).unwrap();
    assert_eq!(table.len(), params.len());
    for (i, row) in table.iter().enumerate() {
        assert_eq!(row[5].as_deref(), Some(params[i].as_str()), "row {i}");
        assert_eq!(row[1].as_deref(), Some("2026-12-11 10:30:00.25+00"));
        assert_eq!(row[4], Some((i64::MAX - i as i64).to_string()));
    }

    let again = apply(&conn, &batch).unwrap();
    assert_eq!(
        again.last(),
        Some(&0),
        "a replayed batch updates and inserts nothing"
    );
    assert_eq!(read(&conn).unwrap(), table);

    let mut changed = params.clone();
    changed[1] = "new".into();
    let mut next = rows(&changed);
    next.as_array_mut().unwrap()[0]["request_params"] = Value::Null;
    let batch = SystemBatch::parse(&export(&next)).unwrap();
    assert_eq!(
        apply(&conn, &batch).unwrap().last(),
        Some(&2),
        "only the two changed rows"
    );
    let after = read(&conn).unwrap();
    assert_eq!(after[0][5], None);
    assert_eq!(after[1][5].as_deref(), Some("new"));
    assert_eq!(after.len(), params.len());
}

/// lakeflow.job_runs as business-spec has it now; `old` leaves out the two
/// columns added after the first exports (workflow_id, workflow_run_id).
fn job_runs(table: &str, old: bool, rows: &Value) -> SystemExport {
    let mut names = vec![
        ("job_id", "string"),
        ("account_id", "string"),
        ("workspace_id", "string"),
        ("kind", "string"),
        ("status", "string"),
        ("owner", "string"),
        ("run_as", "string"),
        ("attempt", "int"),
        ("max_attempts", "int"),
        ("error", "string"),
        ("created_at", "timestamp"),
        ("finished_at", "timestamp"),
        ("updated_at", "timestamp"),
    ];
    if !old {
        names.extend([("workflow_id", "string"), ("workflow_run_id", "string")]);
    }
    SystemExport {
        table: table.into(),
        columns: names
            .into_iter()
            .map(|(name, kind)| SystemColumn {
                name: name.into(),
                column_type: kind.into(),
            })
            .collect(),
        key_columns: vec!["job_id".into()],
        rows_json: rows.to_string(),
    }
}

fn run(job: &str, status: &str, workflow: Option<&str>) -> Value {
    let mut row = json!({
        "job_id": job, "kind": "sql", "status": status, "attempt": 1,
        "max_attempts": 3, "created_at": "2026-12-11T12:00:00Z",
    });
    if let Some(w) = workflow {
        row["workflow_id"] = json!(w);
        row["workflow_run_id"] = json!(format!("{w}-run"));
    }
    row
}

/// Rows changed by each statement of `export`'s batch.
fn apply_export(conn: &duckdb::Connection, export: &SystemExport) -> Vec<usize> {
    apply(conn, &SystemBatch::parse(export).unwrap()).unwrap()
}

fn job_rows(conn: &duckdb::Connection, table: &str) -> Rows {
    let sql = format!(
        "SELECT job_id, status, workflow_id, workflow_run_id FROM lake.{table} ORDER BY job_id"
    );
    let mut stmt = conn.prepare(&sql).unwrap();
    stmt.query_map([], |row| {
        (0..4)
            .map(|i| row.get::<_, Option<String>>(i))
            .collect::<Result<Vec<_>, _>>()
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// Runs the old export, then the current one twice, on `table`; returns the
/// rows after the second run and the rows each MERGE changed.
fn evolve(conn: &duckdb::Connection, table: &str) -> (Rows, Vec<usize>) {
    let old = job_runs(table, true, &json!([run("a", "running", None)]));
    assert_eq!(apply_export(conn, &old).last(), Some(&1));
    let rows = json!([run("a", "succeeded", Some("w1")), run("b", "failed", None)]);
    let new = job_runs(table, false, &rows);
    let first = *apply_export(conn, &new).last().unwrap();
    let after = job_rows(conn, table);
    let replay = *apply_export(conn, &new).last().unwrap();
    assert_eq!(job_rows(conn, table), after, "a replay changes nothing");
    (after, vec![first, replay])
}

fn some(values: &[Option<&str>]) -> Vec<Option<String>> {
    values.iter().map(|v| v.map(String::from)).collect()
}

#[test]
fn a_table_an_older_export_created_gains_the_new_columns() {
    let conn = duckdb::Connection::open_in_memory().unwrap();
    conn.execute_batch("ATTACH ':memory:' AS lake").unwrap();
    let (rows, merged) = evolve(&conn, "lakeflow.job_runs");
    assert_eq!(
        merged,
        vec![2, 0],
        "one update, one insert; the replay none"
    );
    assert_eq!(
        rows,
        vec![
            some(&[Some("a"), Some("succeeded"), Some("w1"), Some("w1-run")]),
            some(&[Some("b"), Some("failed"), None, None]),
        ]
    );
}

/// The dev stack's metastore: its base URL and the first metastore admin.
struct DevStack {
    base: String,
    admin: String,
}

impl DevStack {
    fn from_env() -> Self {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let admins = env("LAKE_METASTORE_ADMINS").unwrap_or_else(|| "admin".into());
        Self {
            base: env("LAKE_METASTORE_URL").unwrap_or_else(|| "http://127.0.0.1:8480".into()),
            admin: admins
                .split(',')
                .next()
                .unwrap_or("admin")
                .trim()
                .to_string(),
        }
    }

    /// One HTTP call; None when the metastore is not reachable.
    fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Option<Value> {
        let url = format!("{}/api{path}", self.base.trim_end_matches('/'));
        let token = format!("devjob:{}", self.admin);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let mut req = reqwest::Client::new()
                .request(method, &url)
                .bearer_auth(token);
            if let Some(b) = body {
                req = req.json(&b);
            }
            let response = match req.send().await {
                Ok(r) => r,
                Err(e) if e.is_connect() => return None,
                Err(e) => panic!("{path}: {e}"),
            };
            let status = response.status();
            let v: Value = response.json().await.unwrap_or(Value::Null);
            assert!(
                status.is_success() || status.as_u16() == 409,
                "{path}: {status} {v}"
            );
            Some(v)
        })
    }

    /// The table's metadata location and its current schema's column names.
    fn table_state(&self, catalog: &str, table: &str) -> (String, Vec<String>) {
        let path = format!(
            "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/lakeflow/tables/{table}"
        );
        let v = self.call(reqwest::Method::GET, &path, None).unwrap();
        let metadata = &v["metadata"];
        let current = &metadata["current-schema-id"];
        let schema = metadata["schemas"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| &s["schema-id"] == current)
            .unwrap();
        let names = schema["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_string())
            .collect();
        (v["metadata-location"].as_str().unwrap().to_string(), names)
    }

    /// DuckDB with the worker's extensions, the catalog attached as `lake`
    /// for the admin acting as a platform job.
    fn attach(&self, catalog: &str) -> duckdb::Connection {
        let conn = duckdb::Connection::open_in_memory().unwrap();
        if let Ok(dir) = std::env::var("LAKE_WORKER_EXTENSION_DIR") {
            conn.execute_batch(&format!("SET extension_directory = '{dir}'"))
                .unwrap();
        }
        for ext in ["httpfs", "avro", "parquet", "iceberg"] {
            conn.execute_batch(&format!("INSTALL {ext}; LOAD {ext};"))
                .unwrap();
        }
        let endpoint = format!(
            "{}/api/2.1/unity-catalog/iceberg",
            self.base.trim_end_matches('/')
        );
        conn.execute_batch(&format!(
            "CREATE TEMPORARY SECRET t (TYPE ICEBERG, TOKEN 'devjob:{}'); \
             ATTACH '{catalog}' AS lake (TYPE ICEBERG, SECRET t, ENDPOINT '{endpoint}', \
             ACCESS_DELEGATION_MODE 'vended_credentials')",
            self.admin
        ))
        .unwrap();
        conn
    }
}

/// The real path: DuckDB's Iceberg catalog commits the added columns
/// through the metastore (AddSchema), the MERGE then writes them, and a
/// replay writes no new metadata. Needs the dev stack; skipped without it.
#[test]
fn an_older_iceberg_system_table_gains_the_new_columns_on_the_dev_stack() {
    let stack = DevStack::from_env();
    let catalog = "agent_test_system_evolution";
    let body = json!({ "name": catalog });
    let created = stack.call(
        reqwest::Method::POST,
        "/2.1/unity-catalog/catalogs",
        Some(body),
    );
    if created.is_none() {
        eprintln!("skipped: the dev stack's metastore is not reachable");
        return;
    }
    let table = format!("job_runs_{}", uuid::Uuid::new_v4().simple());
    let full = format!("lakeflow.{table}");
    let conn = stack.attach(catalog);
    let old = job_runs(&full, true, &json!([run("a", "running", None)]));
    assert_eq!(apply_export(&conn, &old).last(), Some(&1));
    let (before, columns) = stack.table_state(catalog, &table);
    assert_eq!(columns.len(), 13);

    let rows = json!([run("a", "succeeded", Some("w1")), run("b", "failed", None)]);
    let new = job_runs(&full, false, &rows);
    assert_eq!(apply_export(&conn, &new).last(), Some(&2));
    let (evolved, columns) = stack.table_state(catalog, &table);
    assert_ne!(evolved, before);
    assert_eq!(&columns[13..], ["workflow_id", "workflow_run_id"]);
    let after = job_rows(&conn, &full);
    assert_eq!(
        after[0],
        some(&[Some("a"), Some("succeeded"), Some("w1"), Some("w1-run")])
    );
    assert_eq!(after[1], some(&[Some("b"), Some("failed"), None, None]));

    assert_eq!(apply_export(&conn, &new).last(), Some(&0));
    let (replayed, _) = stack.table_state(catalog, &table);
    assert_eq!(replayed, evolved, "a replay writes no new metadata");
    assert_eq!(job_rows(&conn, &full), after);
}
