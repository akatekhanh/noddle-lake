//! vector_sync jobs against an in-memory worker (it writes the export CSV)
//! and embedder.

use super::executor::JobExecutor;
use crate::domain::job::{CatalogToken, ClaimedJob, JobKind, JobOutcome, JobSpec};
use crate::domain::serving::{SourceColumn, WorkspaceDatabase};
use crate::domain::vector::DataToken;
use crate::ports::*;
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct World {
    csv: String,
    /// (catalog, statements, transaction) of each run_sql.
    runs: Vec<(String, Vec<String>, bool)>,
    exports: Vec<(String, String, i64)>,
    embedded: Vec<Vec<String>>,
    deny: bool,
}

type Shared = Arc<Mutex<World>>;

struct Worker1(Shared);

#[async_trait::async_trait]
impl Worker for Worker1 {
    async fn run_sql(&self, run: &SqlRun, _: CancelSignal) -> Result<SqlReport, WorkerError> {
        let mut w = self.0.lock().unwrap();
        w.runs
            .push((run.catalog.clone(), run.statements.clone(), run.transaction));
        Ok(SqlReport {
            attempts: 1,
            row_counts: vec![],
        })
    }
    async fn export(&self, run: &ExportRun, _: CancelSignal) -> Result<ExportReport, WorkerError> {
        let mut w = self.0.lock().unwrap();
        std::fs::create_dir_all(&run.work_dir).unwrap();
        std::fs::write(&run.path, &w.csv).unwrap();
        w.exports.push((
            run.catalog.clone(),
            run.source_table.clone(),
            run.snapshot_id,
        ));
        let col = |name: &str| SourceColumn {
            name: name.into(),
            duckdb_type: "VARCHAR".into(),
            nullable: true,
        };
        Ok(ExportReport {
            columns: vec![col("id"), col("other"), col("body")],
            row_count: 3,
        })
    }
    async fn describe(&self, _: &DescribeRun, _: CancelSignal) -> Result<TargetState, WorkerError> {
        Ok(TargetState::default())
    }
    async fn discard(&self, dir: &Path) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

struct Embed(Shared);

#[async_trait::async_trait]
impl Embedder for Embed {
    async fn embed(
        &self,
        endpoint: &str,
        token: &DataToken,
        inputs: &[String],
    ) -> Result<Vec<Vec<f64>>, EmbedError> {
        assert_eq!((endpoint, token.expose()), ("embed", "data-token"));
        let mut w = self.0.lock().unwrap();
        if w.deny {
            return Err(EmbedError {
                retryable: false,
                message: "denied".into(),
            });
        }
        w.embedded.push(inputs.to_vec());
        Ok(inputs.iter().map(|t| vec![t.len() as f64, 1.0]).collect())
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

fn executor(world: &Shared, with_embedder: bool) -> JobExecutor {
    let root = std::env::temp_dir().join(format!("vector-tests-{}", std::process::id()));
    let ex = JobExecutor::new(
        Arc::new(Worker1(world.clone())),
        Arc::new(NoServing),
        Arc::new(NoTables),
        root,
    );
    if with_embedder {
        ex.with_embedder(Arc::new(Embed(world.clone())))
    } else {
        ex
    }
}

fn job(id: &str, sql: serde_json::Value) -> ClaimedJob {
    ClaimedJob {
        job_id: id.into(),
        attempt: 1,
        spec: JobSpec {
            kind: JobKind::VectorSync,
            run_as: "alice".into(),
            workspace_id: "ws".into(),
            catalog: "ml".into(),
            sql: String::new(),
            serve_copy: None,
            catalog_token: CatalogToken::new("job:t"),
            sync_table: None,
            change_feed: None,
            oltp_provision: None,
            system_export: None,
            compute: None,
            vector_sync: serde_json::from_value(sql).ok(),
            stream_ingest: None,
            workspace_purge: None,
            ai: None,
        },
    }
}

fn spec(endpoint: Option<&str>, dimension: Option<u32>) -> serde_json::Value {
    json!({
        "index_id": "i1", "source_catalog": "sales", "source_table": "sales.s1.docs",
        "snapshot_id": 7, "primary_key": "id", "source_column": "body",
        "index_catalog": "ml", "index_table": "ml.s1.docs_idx",
        "embedding_endpoint": endpoint, "embedding_dimension": dimension,
        "data_token": endpoint.map(|_| "data-token"),
    })
}

fn run(ex: &JobExecutor, job: &ClaimedJob) -> JobOutcome {
    let (_tx, cancel) = tokio::sync::watch::channel(false);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(ex.execute(job, cancel, &Quiet))
}

#[test]
fn text_indexes_are_embedded_and_replaced_in_one_commit() {
    let world = Shared::default();
    world.lock().unwrap().csv = "1,x,\"hello, world\"\n2,y,\\N\n3,z,hi\n".into();
    let ex = executor(&world, true);
    assert!(ex.kinds().contains(&JobKind::VectorSync));
    let outcome = run(&ex, &job("j1", spec(Some("embed"), None)));
    let JobOutcome::Succeeded { summary } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(summary["indexed_rows"], 2);
    assert_eq!(summary["skipped_rows"], 1);
    let w = world.lock().unwrap();
    assert_eq!(w.exports, vec![("sales".into(), "sales.s1.docs".into(), 7)]);
    assert_eq!(
        w.embedded,
        vec![vec!["hello, world".to_string(), "hi".into()]]
    );
    let (catalog, statements, transaction) = &w.runs[0];
    assert_eq!((catalog.as_str(), *transaction), ("ml", true));
    assert_eq!(statements[0], "DELETE FROM \"lake\".\"s1\".\"docs_idx\"");
    assert_eq!(
        statements[1],
        "INSERT INTO \"lake\".\"s1\".\"docs_idx\" (\"id\", \"body\", \"embedding\") VALUES \
         ('1', 'hello, world', '[12.0,1.0]'), ('3', 'hi', '[2.0,1.0]')"
    );
}

#[test]
fn vector_columns_need_no_gateway() {
    let world = Shared::default();
    world.lock().unwrap().csv = "1,x,\"[1.0, 2.0]\"\n".into();
    let ex = executor(&world, true);
    let outcome = run(&ex, &job("j2", spec(None, Some(2))));
    assert!(
        matches!(outcome, JobOutcome::Succeeded { .. }),
        "{outcome:?}"
    );
    let w = world.lock().unwrap();
    assert!(w.embedded.is_empty());
    assert!(w.runs[0].1[1].ends_with("VALUES ('1', '[1.0,2.0]')"));
}

#[test]
fn failures_are_final_and_quote_nothing() {
    let world = Shared::default();
    world.lock().unwrap().csv = "1,x,\"[1.0]\"\n".into();
    let ex = executor(&world, true);
    let outcome = run(&ex, &job("j3", spec(None, Some(2))));
    assert!(
        matches!(&outcome, JobOutcome::Failed { retryable: false, error } if !error.contains("1.0")),
        "{outcome:?}"
    );
    world.lock().unwrap().deny = true;
    world.lock().unwrap().csv = "1,x,secret text\n".into();
    let outcome = run(&ex, &job("j4", spec(Some("embed"), None)));
    assert!(
        matches!(&outcome, JobOutcome::Failed { retryable: false, error } if !error.contains("secret")),
        "{outcome:?}"
    );
    let outcome = run(&ex, &job("j5", json!({"index_id": "i1"})));
    assert!(matches!(
        outcome,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
    assert!(world.lock().unwrap().runs.is_empty(), "nothing was written");
}

#[test]
fn without_an_embedder_vector_sync_is_not_announced() {
    let ex = executor(&Shared::default(), false);
    assert!(!ex.kinds().contains(&JobKind::VectorSync));
}
