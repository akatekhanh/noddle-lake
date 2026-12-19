//! stream_ingest jobs against an in-memory broker and worker: offsets
//! resume from the table, runs stop at the watermark seen at start, a
//! missing table is created, secrets and failures are handled.

use super::executor::JobExecutor;
use crate::domain::job::{CatalogToken, ClaimedJob, JobKind, JobOutcome, JobSpec};
use crate::domain::serving::{SourceColumn, WorkspaceDatabase};
use crate::domain::stream::{BrokerPassword, BrokerSettings, StreamIngest, StreamRecord};
use crate::ports::*;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

const CONN: &str = "0b1c2d3e-0000-4000-8000-000000000001";

#[derive(Default)]
struct World {
    /// topic -> partitions -> records (offset = index + earliest).
    topics: BTreeMap<String, Vec<Vec<StreamRecord>>>,
    /// Describe answer; None = the table does not exist.
    table: Option<TargetState>,
    runs: Vec<(Vec<String>, bool)>,
    password_seen: Option<String>,
    fail_commit: bool,
    unreachable: bool,
}

type Shared = Arc<Mutex<World>>;

struct FakeWorker(Shared);

#[async_trait::async_trait]
impl Worker for FakeWorker {
    async fn run_sql(&self, run: &SqlRun, _: CancelSignal) -> Result<SqlReport, WorkerError> {
        let mut w = self.0.lock().unwrap();
        if w.fail_commit && run.transaction {
            return Err(WorkerError {
                kind: WorkerErrorKind::Transient,
                category: "TransactionContext Error".into(),
            });
        }
        w.runs.push((run.statements.clone(), run.transaction));
        Ok(SqlReport {
            attempts: 1,
            row_counts: vec![],
        })
    }
    async fn export(&self, _: &ExportRun, _: CancelSignal) -> Result<ExportReport, WorkerError> {
        unreachable!("stream_ingest never exports")
    }
    async fn describe(&self, _: &DescribeRun, _: CancelSignal) -> Result<TargetState, WorkerError> {
        self.0.lock().unwrap().table.clone().ok_or(WorkerError {
            kind: WorkerErrorKind::Failed,
            category: "Catalog Error".into(),
        })
    }
    async fn discard(&self, _: &Path) {}
}

struct FakeBroker(Shared);

#[async_trait::async_trait]
impl Broker for FakeBroker {
    async fn connect(
        &self,
        _: &BrokerSettings,
        password: Option<&BrokerPassword>,
    ) -> Result<Box<dyn BrokerSession>, BrokerError> {
        let mut w = self.0.lock().unwrap();
        if w.unreachable {
            return Err(BrokerError::retryable("cannot reach the broker"));
        }
        w.password_seen = password.map(|p| p.expose().to_string());
        Ok(Box::new(FakeSession(self.0.clone())))
    }
}

struct FakeSession(Shared);

#[async_trait::async_trait]
impl BrokerSession for FakeSession {
    async fn partitions(&self, topic: &str) -> Result<Option<Vec<i32>>, BrokerError> {
        let w = self.0.lock().unwrap();
        Ok(w.topics.get(topic).map(|p| (0..p.len() as i32).collect()))
    }
    async fn watermarks(&self, topic: &str, partition: i32) -> Result<(i64, i64), BrokerError> {
        let w = self.0.lock().unwrap();
        let p = &w.topics[topic][partition as usize];
        let earliest = p.first().map_or(0, |r| r.offset);
        Ok((earliest, p.last().map_or(earliest, |r| r.offset + 1)))
    }
    async fn fetch(
        &self,
        topic: &str,
        partition: i32,
        offset: i64,
        _: i32,
    ) -> Result<Vec<StreamRecord>, BrokerError> {
        let w = self.0.lock().unwrap();
        let p = &w.topics[topic][partition as usize];
        // Two records per fetch, like a small max_bytes.
        Ok(p.iter()
            .filter(|r| r.offset >= offset)
            .take(2)
            .cloned()
            .collect())
    }
}

struct Secrets;

impl ConnectionSecrets for Secrets {
    fn get(&self, connection_id: &str, key: &str) -> Result<Option<String>, String> {
        Ok((connection_id == CONN && key == "sasl_password").then(|| "pw-value".to_string()))
    }
}

struct Quiet;

impl ProgressSink for Quiet {
    fn report(&self, _: &str, _: &str, _: f64) {}
}

struct NoTables;

#[async_trait::async_trait]
impl TableDirectory for NoTables {
    async fn table_id(&self, _: &str, _: &CatalogToken) -> Result<String, DirectoryError> {
        Ok("t".into())
    }
}

struct NoServing;

#[async_trait::async_trait]
impl ServingStore for NoServing {
    async fn ensure_workspace(&self, _: &WorkspaceDatabase) -> Result<(), ServingError> {
        Ok(())
    }
    async fn replace_mart(&self, _: &MartLoad) -> Result<u64, ServingError> {
        Ok(0)
    }
}

fn records(from: i64, n: i64) -> Vec<StreamRecord> {
    (from..from + n)
        .map(|offset| StreamRecord {
            offset,
            timestamp_ms: 1_765_000_000_000 + offset,
            key: None,
            value: Some(format!("{{\"n\":{offset}}}").into_bytes()),
        })
        .collect()
}

fn world() -> Shared {
    let w = World {
        topics: [("orders".to_string(), vec![records(0, 5), records(10, 3)])].into(),
        ..World::default()
    };
    Arc::new(Mutex::new(w))
}

fn executor(world: &Shared) -> JobExecutor {
    JobExecutor::new(
        Arc::new(FakeWorker(world.clone())),
        Arc::new(NoServing),
        Arc::new(NoTables),
        std::env::temp_dir().join("lake-agent-stream-tests"),
    )
    .with_broker(Arc::new(FakeBroker(world.clone())), Arc::new(Secrets))
}

fn job(options: &[(&str, &str)], start: &str, max_records: u64) -> ClaimedJob {
    let mut all: BTreeMap<String, String> = [
        ("bootstrap_servers", "127.0.0.1:19092"),
        ("connection_id", CONN),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    all.extend(options.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    ClaimedJob {
        job_id: "j1".into(),
        attempt: 1,
        spec: JobSpec {
            kind: JobKind::StreamIngest,
            run_as: "alice".into(),
            workspace_id: "ws".into(),
            catalog: "lake1".into(),
            sql: String::new(),
            serve_copy: None,
            catalog_token: CatalogToken::new("job:t"),
            sync_table: None,
            change_feed: None,
            oltp_provision: None,
            system_export: None,
            compute: None,
            vector_sync: None,
            stream_ingest: Some(StreamIngest {
                connection: "rp".into(),
                options: all,
                topics: vec!["orders".into()],
                target_table: "lake1.bronze.orders".into(),
                format: "json".into(),
                starting_offsets: start.into(),
                max_records,
            }),
            workspace_purge: None,
            ai: None,
        },
    }
}

async fn run(ex: &JobExecutor, job: &ClaimedJob) -> JobOutcome {
    let (_tx, rx) = tokio::sync::watch::channel(false);
    ex.execute(job, rx, &Quiet).await
}

fn bronze(props: &[(&str, &str)]) -> TargetState {
    let col = |name: &str, ty: &str| SourceColumn {
        name: name.into(),
        duckdb_type: ty.into(),
        nullable: true,
    };
    TargetState {
        columns: vec![
            col("_topic", "VARCHAR"),
            col("_partition", "INTEGER"),
            col("_offset", "BIGINT"),
            col("_timestamp", "TIMESTAMP WITH TIME ZONE"),
            col("_key", "VARCHAR"),
            col("value", "VARCHAR"),
        ],
        properties: props
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

#[tokio::test]
async fn a_first_run_creates_the_table_and_appends_everything_in_one_commit() {
    let w = world();
    let ex = executor(&w);
    assert!(ex.kinds().contains(&JobKind::StreamIngest));
    let JobOutcome::Succeeded { summary } = run(&ex, &job(&[], "earliest", 100)).await else {
        panic!("the run failed")
    };
    assert_eq!(summary["records"], 8);
    assert_eq!(summary["last_offsets"]["orders/0"], 4);
    assert_eq!(summary["last_offsets"]["orders/1"], 12);
    assert_eq!(summary["lost_offsets"], 0);
    let text = summary.to_string();
    assert!(!text.contains("\"n\""), "no message content in the summary");
    let w = w.lock().unwrap();
    assert_eq!(w.runs.len(), 2, "the DDL, then one append transaction");
    assert!(w.runs[0].0[0].starts_with("CREATE TABLE IF NOT EXISTS"));
    let (append, transaction) = &w.runs[1];
    assert!(*transaction);
    assert!(append[0].contains("('orders', 0, 0,"));
    assert!(
        append
            .last()
            .unwrap()
            .contains("'noddle.stream.next.orders.1': '13'")
    );
}

#[tokio::test]
async fn a_run_resumes_after_the_tables_offsets_and_stops_at_max_records() {
    let w = world();
    w.lock().unwrap().table = Some(bronze(&[("row-offset:orders:0", "2")]));
    let ex = executor(&w);
    let JobOutcome::Succeeded { summary } = run(&ex, &job(&[], "earliest", 3)).await else {
        panic!("the run failed")
    };
    // Partition 0 resumes at 3; round-robin with partition 1 from 10.
    assert_eq!(summary["records"], 3);
    assert_eq!(summary["capped"], true);
    let w = w.lock().unwrap();
    let append = w.runs[0].0.join("\n");
    assert!(
        !append.contains("('orders', 0, 2,"),
        "offset 2 is already in"
    );
    assert!(append.contains("('orders', 0, 3,") && append.contains("('orders', 1, 10,"));
}

#[tokio::test]
async fn nothing_new_commits_nothing_and_latest_remembers_where_it_started() {
    let w = world();
    w.lock().unwrap().table = Some(bronze(&[
        ("row-offset:orders:0", "4"),
        ("noddle.stream.next.orders.1", "13"),
    ]));
    let ex = executor(&w);
    let JobOutcome::Succeeded { summary } = run(&ex, &job(&[], "earliest", 100)).await else {
        panic!("the run failed")
    };
    assert_eq!(summary["records"], 0);
    assert!(w.lock().unwrap().runs.is_empty(), "no commit without news");
    let w2 = world();
    w2.lock().unwrap().table = Some(bronze(&[]));
    let ex = executor(&w2);
    let JobOutcome::Succeeded { summary } = run(&ex, &job(&[], "latest", 100)).await else {
        panic!("the run failed")
    };
    assert_eq!(summary["records"], 0);
    let runs = &w2.lock().unwrap().runs;
    assert_eq!(runs.len(), 1, "only the start offsets are committed");
    assert!(runs[0].0[0].contains("'noddle.stream.next.orders.0': '5'"));
}

#[tokio::test]
async fn failures_are_classified_and_secrets_stay_out_of_outcomes() {
    let sasl = [
        ("security_protocol", "SASL_PLAINTEXT"),
        ("sasl_mechanism", "SCRAM-SHA-256"),
        ("username", "ingest"),
    ];
    let w = world();
    w.lock().unwrap().fail_commit = true;
    let ex = executor(&w);
    let out = run(&ex, &job(&sasl, "earliest", 100)).await;
    assert!(
        matches!(
            &out,
            JobOutcome::Failed {
                retryable: true,
                ..
            }
        ),
        "{out:?}"
    );
    assert!(!format!("{out:?}").contains("pw-value"));
    assert_eq!(w.lock().unwrap().password_seen.as_deref(), Some("pw-value"));
    w.lock().unwrap().unreachable = true;
    let out = run(&ex, &job(&[], "earliest", 100)).await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: true,
            ..
        }
    ));
    let mut missing = job(&[], "earliest", 100);
    if let Some(s) = missing.spec.stream_ingest.as_mut() {
        s.topics = vec!["nope".into()];
    }
    w.lock().unwrap().unreachable = false;
    let out = run(&ex, &missing).await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
    let mut other = job(&sasl, "earliest", 100);
    if let Some(s) = other.spec.stream_ingest.as_mut() {
        s.options.insert(
            "connection_id".into(),
            "0b1c2d3e-0000-4000-8000-0000000000ff".into(),
        );
    }
    let out = run(&ex, &other).await;
    assert!(
        matches!(&out, JobOutcome::Failed { retryable: false, error } if error.contains("sasl_password")),
        "{out:?}"
    );
}

#[tokio::test]
async fn a_table_of_another_shape_is_refused() {
    let w = world();
    let mut wrong = bronze(&[]);
    wrong.columns.truncate(4);
    w.lock().unwrap().table = Some(wrong);
    let out = run(&executor(&w), &job(&[], "earliest", 100)).await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
}
