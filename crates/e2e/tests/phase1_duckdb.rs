//! Phase-1 exit criteria that need DuckDB (contracts/architecture.yaml
//! #rollout.phase_1): lake-worker processes against a metastore started by
//! the harness, on the dev stack.

use lake_e2e::harness::{Stack, WorkerOutput, unique};
use serde_json::json;
use std::time::{Duration, Instant};

const USER: &str = "e2e_writer";

async fn table_with_rows(stack: &Stack) -> (String, String) {
    let sb = stack.sandbox(USER, &[]).await.unwrap();
    let table = format!("lake.{}.{}", sb.schema, unique("t"));
    stack
        .worker(&sb.catalog, USER)
        .unwrap()
        .sql(&format!("CREATE TABLE {table} (id INTEGER, v VARCHAR)"))
        .sql(&format!(
            "INSERT INTO {table} VALUES (1, 'a'), (2, 'b'), (3, 'c')"
        ))
        .run()
        .unwrap()
        .expect_ok();
    (sb.catalog, table)
}

fn select_all(stack: &Stack, catalog: &str, table: &str, extra: &[&str]) -> WorkerOutput {
    stack
        .worker(catalog, USER)
        .unwrap()
        .args(extra)
        .sql(&format!("SELECT id, v FROM {table} ORDER BY id"))
        .run()
        .unwrap()
}

#[tokio::test]
async fn exit_duckdb_iceberg_attach_unchanged_round_trip() {
    let stack = Stack::up().unwrap();
    let (catalog, table) = table_with_rows(&stack).await;
    // A fresh process (new DuckDB, new ATTACH) sees the committed rows.
    let out = select_all(&stack, &catalog, &table, &[]).expect_ok();
    assert_eq!(
        out.rows(0),
        vec![
            &json!({"id": 1, "v": "a"}),
            &json!({"id": 2, "v": "b"}),
            &json!({"id": 3, "v": "c"})
        ]
    );
}

#[tokio::test]
async fn exit_r02_storage_endpoint_comes_from_load_table_config() {
    let stack = Stack::up().unwrap();
    let (catalog, table) = table_with_rows(&stack).await;
    // The worker env is scrubbed of AWS_*/S3_*/LAKE_S3*/LAKE_STS* and it never
    // creates a storage secret; the only S3 settings come from loadTable.
    let out = stack
        .worker(&catalog, USER)
        .unwrap()
        .sql(&format!("SELECT count(*) AS n FROM {table}"))
        .sql("SELECT name, type, persistent, storage, secret_string FROM duckdb_secrets()")
        .run()
        .unwrap()
        .expect_ok();
    assert_eq!(out.rows(0), vec![&json!({"n": 3})]);
    // The only secret in the session is the in-memory catalog token: the
    // iceberg extension keeps the vended credentials (and the s3.endpoint from
    // loadTable) per table, so the read above reached RustFS with no
    // client-side S3 secret, endpoint or AWS environment at all.
    let secrets = out.rows(1);
    assert_eq!(secrets.len(), 1, "{secrets:?}");
    assert_eq!(secrets[0]["type"], json!("iceberg"));
    assert_eq!(
        secrets[0]["persistent"],
        json!(false),
        "R-08: no persistent secret"
    );
    assert_eq!(secrets[0]["storage"], json!("memory"));
}

#[tokio::test]
async fn exit_r08_external_access_off_still_reads_s3() {
    let stack = Stack::up().unwrap();
    let (catalog, table) = table_with_rows(&stack).await;
    // The strict policy sets enable_external_access=false after ATTACH and
    // then lock_configuration=true; the read still goes to RustFS.
    let out = stack
        .worker(&catalog, USER)
        .unwrap()
        .sql("SELECT current_setting('enable_external_access') AS ext, current_setting('lock_configuration') AS locked")
        .sql(&format!("SELECT count(*) AS n FROM {table}"))
        .run()
        .unwrap()
        .expect_ok();
    assert_eq!(out.rows(0), vec![&json!({"ext": false, "locked": true})]);
    assert_eq!(out.rows(1), vec![&json!({"n": 3})]);

    // The lockdown holds: local files are blocked and settings are locked.
    for sql in [
        "SELECT * FROM read_csv('/etc/hosts')",
        "SET enable_external_access = true",
        "SET allow_persistent_secrets = true",
    ] {
        let denied = stack
            .worker(&catalog, USER)
            .unwrap()
            .sql(sql)
            .run()
            .unwrap();
        assert!(!denied.ok, "lockdown let through: {sql}");
    }
}

#[tokio::test]
async fn exit_two_concurrent_merges_one_commits_one_retries() {
    let stack = Stack::up().unwrap();
    let (catalog, table) = table_with_rows(&stack).await;
    let dir = std::env::temp_dir().join(unique("lake-merge"));
    std::fs::create_dir_all(&dir).unwrap();
    let barrier = dir.join("go");

    let merge = |id: i32, v: &str| {
        format!(
            "MERGE INTO {table} AS t USING (SELECT {id} AS id, '{v}' AS v) AS s ON t.id = s.id \
             WHEN MATCHED THEN UPDATE SET v = s.v WHEN NOT MATCHED THEN INSERT VALUES (s.id, s.v)"
        )
    };
    let spawn = |sql: String| {
        stack
            .worker(&catalog, USER)
            .unwrap()
            .args(&[
                "--commit-barrier",
                barrier.to_str().unwrap(),
                "--max-attempts",
                "3",
                "--backoff-ms",
                "100",
            ])
            .sql(&sql)
            .spawn()
            .unwrap()
    };
    let a = spawn(merge(1, "from-a"));
    let b = spawn(merge(2, "from-b"));

    // Both have run their MERGE on the same snapshot and wait before COMMIT.
    let deadline = Instant::now() + Duration::from_secs(120);
    while std::fs::read_dir(&dir).unwrap().count() < 2 {
        assert!(
            Instant::now() < deadline,
            "workers never reached the commit barrier"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::write(&barrier, b"").unwrap();

    let outs: Vec<WorkerOutput> = [a, b]
        .into_iter()
        .map(|c| c.wait_with_output().unwrap().into())
        .collect();
    for o in &outs {
        assert!(
            o.ok,
            "a MERGE failed for good:\n{}\n{:?}",
            o.stderr, o.lines
        );
    }
    let retries: Vec<_> = outs.iter().flat_map(|o| o.events("retry")).collect();
    assert_eq!(retries.len(), 1, "exactly one worker retries: {retries:?}");
    let error = retries[0]["error"].as_str().unwrap_or_default();
    assert!(
        error.starts_with("commit conflict"),
        "retry was not a commit conflict: {error}"
    );
    let attempts: Vec<_> = outs
        .iter()
        .map(|o| o.events("done")[0]["attempts"].clone())
        .collect();
    assert!(
        attempts.contains(&json!(1)) && attempts.contains(&json!(2)),
        "{attempts:?}"
    );

    // Both changes landed: the retry re-ran on the new snapshot.
    let out = select_all(&stack, &catalog, &table, &[]).expect_ok();
    assert_eq!(
        out.rows(0),
        vec![
            &json!({"id": 1, "v": "from-a"}),
            &json!({"id": 2, "v": "from-b"}),
            &json!({"id": 3, "v": "c"})
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
