//! The executor and dispatcher with the system_export kind.

use super::{GOLDEN_MERGE, audit_export};
use crate::application::dispatcher::Dispatcher;
use crate::application::executor::JobExecutor;
use crate::application::protocol::{Inbound, Outbound};
use crate::domain::job::{CatalogToken, ClaimedJob, JobKind, JobOutcome, JobSpec, SystemExport};
use crate::ports::*;
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Records each run; fails as told.
#[derive(Default)]
pub(super) struct RecordingWorker {
    pub(super) runs: Mutex<Vec<SqlRun>>,
    fail: Option<WorkerErrorKind>,
}

#[async_trait::async_trait]
impl Worker for RecordingWorker {
    async fn run_sql(&self, run: &SqlRun, _: CancelSignal) -> Result<SqlReport, WorkerError> {
        self.runs.lock().unwrap().push(run.clone());
        match self.fail {
            Some(kind) => Err(WorkerError {
                kind,
                category: "TransactionContext Error".into(),
            }),
            None => Ok(SqlReport {
                attempts: 1,
                row_counts: vec![0, 0, 1],
            }),
        }
    }
    async fn export(&self, _: &ExportRun, _: CancelSignal) -> Result<ExportReport, WorkerError> {
        unreachable!("system exports never export")
    }
    async fn describe(&self, _: &DescribeRun, _: CancelSignal) -> Result<TargetState, WorkerError> {
        unreachable!("system exports never describe")
    }
    async fn discard(&self, _: &Path) {}
}

pub(super) struct NoServing;

#[async_trait::async_trait]
impl ServingStore for NoServing {
    async fn ensure_workspace(
        &self,
        _: &crate::domain::serving::WorkspaceDatabase,
    ) -> Result<(), ServingError> {
        unreachable!()
    }
    async fn replace_mart(&self, _: &MartLoad) -> Result<u64, ServingError> {
        unreachable!()
    }
}

pub(super) struct NoTables;

#[async_trait::async_trait]
impl TableDirectory for NoTables {
    async fn table_id(&self, _: &str, _: &CatalogToken) -> Result<String, DirectoryError> {
        unreachable!()
    }
}

pub(super) struct NoProgress;

impl ProgressSink for NoProgress {
    fn report(&self, _: &str, _: &str, _: f64) {}
}

pub(super) fn export_job(export: Option<SystemExport>) -> ClaimedJob {
    ClaimedJob {
        job_id: "x1".into(),
        attempt: 1,
        spec: JobSpec {
            kind: JobKind::SystemExport,
            run_as: "system".into(),
            workspace_id: String::new(),
            catalog: "system".into(),
            sql: String::new(),
            serve_copy: None,
            catalog_token: CatalogToken::new("job:t"),
            sync_table: None,
            change_feed: None,
            oltp_provision: None,
            system_export: export,
            compute: None,
            vector_sync: None,
            stream_ingest: None,
            workspace_purge: None,
            ai: None,
        },
    }
}

async fn run(worker: Arc<RecordingWorker>, job: &ClaimedJob) -> JobOutcome {
    let executor = JobExecutor::new(
        worker,
        Arc::new(NoServing),
        Arc::new(NoTables),
        std::env::temp_dir(),
    );
    let cancel = tokio::sync::watch::channel(false).1;
    executor.execute(job, cancel, &NoProgress).await
}

#[tokio::test]
async fn the_executor_runs_ddl_then_one_merge_as_system_and_reports_counts_only() {
    let worker = Arc::new(RecordingWorker::default());
    let out = run(worker.clone(), &export_job(Some(audit_export()))).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert_eq!(summary, json!({"rows": 2, "table": "access.audit"}));
    assert!(!summary.to_string().contains("alice"));
    let runs = worker.runs.lock().unwrap();
    assert_eq!(runs.len(), 1, "one worker run");
    assert_eq!(runs[0].catalog, "system");
    assert_eq!(runs[0].token.expose(), "job:t");
    assert!(
        !runs[0].transaction,
        "DDL commits on its own, then the MERGE"
    );
    assert_eq!(runs[0].statements.last().unwrap(), GOLDEN_MERGE);
}

#[tokio::test]
async fn bad_batches_fail_for_good_and_commit_conflicts_are_retried() {
    let worker = Arc::new(RecordingWorker::default());
    let mut bad = audit_export();
    bad.rows_json = "[]".into();
    let out = run(worker.clone(), &export_job(Some(bad))).await;
    assert_eq!(
        out,
        JobOutcome::failed("rows_json must be a non-empty JSON array", false)
    );
    let out = run(worker.clone(), &export_job(None)).await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
    let mut not_system = export_job(Some(audit_export()));
    not_system.spec.run_as = "alice".into();
    let out = run(worker.clone(), &not_system).await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
    assert!(worker.runs.lock().unwrap().is_empty(), "nothing ran");

    let conflict = Arc::new(RecordingWorker {
        fail: Some(WorkerErrorKind::CommitConflict),
        ..RecordingWorker::default()
    });
    let out = run(conflict, &export_job(Some(audit_export()))).await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: true,
            ..
        }
    ));
    let failed = Arc::new(RecordingWorker {
        fail: Some(WorkerErrorKind::Failed),
        ..RecordingWorker::default()
    });
    let out = run(failed, &export_job(Some(audit_export()))).await;
    assert_eq!(
        out,
        JobOutcome::failed("Failed: TransactionContext Error", false)
    );
}

#[test]
fn system_export_is_announced_and_claimed() {
    let executor = JobExecutor::new(
        Arc::new(RecordingWorker::default()),
        Arc::new(NoServing),
        Arc::new(NoTables),
        std::env::temp_dir(),
    );
    assert!(executor.kinds().contains(&JobKind::SystemExport));
    let mut d = Dispatcher::new(1, "t").with_kinds(executor.kinds());
    let Outbound::Hello { capabilities, .. } = d.hello() else {
        panic!("hello")
    };
    assert!(capabilities.contains(&JobKind::SystemExport));
    assert_eq!(JobKind::SystemExport.as_str(), "system_export");
    let claim = d.on_message(Inbound::Offer {
        job_id: "x1".into(),
        kind: "system_export".into(),
    });
    assert_eq!(claim.len(), 1);
}
