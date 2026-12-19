//! AC-INS-01, the data plane's half for jobs: every attempt of a sql job is
//! logged in the statement log with its text, in the gateway's line format,
//! and the query.history export turns it into a row with that text; the
//! summary the control plane receives holds counts and times only.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use lake_agent::adapters::statement_log::StatementLogDir;
use lake_agent::application::executor::JobExecutor;
use lake_agent::domain::job::{
    CatalogToken, ClaimedJob, ComputeSpec, JobKind, JobOutcome, JobSpec,
};
use lake_agent::domain::query_history::{cued_statements, history_row};
use lake_agent::domain::serving::WorkspaceDatabase;
use lake_agent::ports::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

const SQL: &str = "INSERT INTO s.t SELECT 'top secret' AS v";

/// Succeeds with three rows, or fails with `fail`.
struct Worker1(Option<WorkerErrorKind>);

#[async_trait::async_trait]
impl Worker for Worker1 {
    async fn run_sql(&self, run: &SqlRun, _: CancelSignal) -> Result<SqlReport, WorkerError> {
        assert_eq!(run.statements, vec![SQL.to_string()]);
        match self.0 {
            Some(kind) => Err(WorkerError {
                kind,
                category: "Binder Error".into(),
            }),
            None => Ok(SqlReport {
                attempts: 1,
                row_counts: vec![3],
            }),
        }
    }
    async fn export(&self, _: &ExportRun, _: CancelSignal) -> Result<ExportReport, WorkerError> {
        unreachable!("sql jobs export nothing")
    }
    async fn describe(&self, _: &DescribeRun, _: CancelSignal) -> Result<TargetState, WorkerError> {
        Ok(TargetState::default())
    }
    async fn discard(&self, _: &Path) {}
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

struct NoTables;

#[async_trait::async_trait]
impl TableDirectory for NoTables {
    async fn table_id(&self, _: &str, _: &CatalogToken) -> Result<String, DirectoryError> {
        Ok(String::new())
    }
}

struct NoProgress;

impl ProgressSink for NoProgress {
    fn report(&self, _: &str, _: &str, _: f64) {}
}

fn job(id: Uuid, ws: Uuid, account: Uuid, compute: Uuid) -> ClaimedJob {
    let claims = URL_SAFE_NO_PAD.encode(json!({ "acc": account, "sub": "carol" }).to_string());
    ClaimedJob {
        job_id: id.to_string(),
        attempt: 1,
        spec: JobSpec {
            kind: JobKind::Sql,
            run_as: "carol".into(),
            workspace_id: ws.to_string(),
            catalog: "main".into(),
            sql: SQL.into(),
            serve_copy: None,
            catalog_token: CatalogToken::new(format!("job:{claims}.sig")),
            sync_table: None,
            change_feed: None,
            oltp_provision: None,
            system_export: None,
            compute: Some(ComputeSpec {
                compute_id: compute.to_string(),
                engine: "duckdb".into(),
                size: "small".into(),
                threads: 2,
                memory_gb: 4,
            }),
            vector_sync: None,
            stream_ingest: None,
            workspace_purge: None,
            ai: None,
        },
    }
}

async fn run(dir: &Path, worker: Worker1, job: &ClaimedJob) -> JobOutcome {
    let log = Arc::new(StatementLogDir::new(dir.to_path_buf()));
    let executor = JobExecutor::new(
        Arc::new(worker),
        Arc::new(NoServing),
        Arc::new(NoTables),
        dir.join("work"),
    )
    .with_archive(log.clone())
    .with_journal(log);
    let cancel = tokio::sync::watch::channel(false).1;
    executor.execute(job, cancel, &NoProgress).await
}

/// The query.history row of `id` the export would write, if any.
async fn exported_row(dir: &Path, id: Uuid, ws: Uuid) -> Option<Value> {
    let cue = json!([{ "statement_id": id, "workspace_id": ws,
        "start_time": "2000-01-01T00:00:00Z" }]);
    let cue = cued_statements(&cue.to_string()).ok()?;
    let archive = StatementLogDir::new(dir.to_path_buf());
    let lines = archive
        .lines_of(&BTreeSet::from([id]), cue.since_ms)
        .await
        .ok()?;
    lines
        .iter()
        .filter_map(|l| history_row(l, &cue).map(|(_, r)| r))
        .max_by(|a, b| a["event_time"].as_str().cmp(&b["event_time"].as_str()))
}

// covers("AC-INS-01")
#[tokio::test]
async fn a_sql_job_s_statement_reaches_query_history_with_its_text_in_the_data_plane_only() {
    let dir = std::env::temp_dir().join(format!("job-stmt-{}", Uuid::new_v4()));
    let (id, ws, account, compute) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let out = run(&dir, Worker1(None), &job(id, ws, account, compute)).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert!(!summary.to_string().contains("top secret"), "{summary}");
    assert_eq!(summary["row_counts"], json!([3]));
    assert!(summary["started_at"].as_i64().unwrap() > 0);
    assert!(summary["duration_ms"].as_i64().unwrap() >= 0);

    let row = exported_row(&dir, id, ws).await.unwrap();
    assert_eq!(row["statement_text"], SQL);
    assert_eq!(row["statement_kind"], "INSERT");
    assert_eq!(row["status"], "succeeded");
    assert_eq!(row["rows"], 3);
    assert_eq!(row["principal"], "carol");
    assert_eq!(row["account_id"], account.to_string());
    assert_eq!(row["compute_id"], compute.to_string());
    tokio::fs::remove_dir_all(dir).await.unwrap();
}

// covers("AC-INS-01")
#[tokio::test]
async fn a_failed_attempt_is_logged_with_an_error_class_and_the_last_attempt_wins() {
    let dir = std::env::temp_dir().join(format!("job-stmt-{}", Uuid::new_v4()));
    let (id, ws) = (Uuid::new_v4(), Uuid::new_v4());
    let claimed = job(id, ws, Uuid::new_v4(), Uuid::new_v4());
    let failed = run(&dir, Worker1(Some(WorkerErrorKind::Failed)), &claimed).await;
    assert_eq!(failed, JobOutcome::failed("Failed: Binder Error", false));
    let row = exported_row(&dir, id, ws).await.unwrap();
    assert_eq!(
        (row["status"].clone(), row["error_class"].clone()),
        (json!("failed"), json!("BINDER_ERROR"))
    );
    assert_eq!(row["statement_text"], SQL);
    run(&dir, Worker1(None), &claimed).await;
    assert_eq!(
        exported_row(&dir, id, ws).await.unwrap()["status"],
        "succeeded"
    );
    tokio::fs::remove_dir_all(dir).await.unwrap();
}
