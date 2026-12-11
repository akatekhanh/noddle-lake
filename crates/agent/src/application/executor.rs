//! Runs one claimed job to an outcome: SQL in a worker, or a serve copy
//! (export the pinned snapshot, then swap it into the serving engine).
//! Everything that leaves through the outcome is a count or a name.

use crate::domain::job::{ClaimedJob, JobKind, JobOutcome, ServeCopy};
use crate::domain::serving::{
    MartComment, ServingColumn, WorkspaceDatabase, check_table_name, serving_column,
};
use crate::ports::{
    CancelSignal, ExportRun, MartLoad, ProgressSink, ServingStore, SqlRun, TableDirectory, Worker,
    WorkerError, WorkerErrorKind,
};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

pub struct JobExecutor {
    worker: Arc<dyn Worker>,
    serving: Arc<dyn ServingStore>,
    tables: Arc<dyn TableDirectory>,
    work_root: PathBuf,
}

/// A failed step, already phrased for the control plane.
struct StepFailure(JobOutcome);

impl From<WorkerError> for StepFailure {
    fn from(e: WorkerError) -> Self {
        let retryable = !matches!(e.kind, WorkerErrorKind::Failed);
        match e.kind {
            WorkerErrorKind::Cancelled => Self(JobOutcome::Cancelled),
            _ => Self(JobOutcome::failed(e.to_string(), retryable)),
        }
    }
}

fn fatal(error: impl std::fmt::Display) -> StepFailure {
    StepFailure(JobOutcome::failed(error.to_string(), false))
}

fn transient(error: impl std::fmt::Display) -> StepFailure {
    StepFailure(JobOutcome::failed(error.to_string(), true))
}

impl JobExecutor {
    /// `work_root` holds one scratch directory per job attempt.
    pub fn new(
        worker: Arc<dyn Worker>,
        serving: Arc<dyn ServingStore>,
        tables: Arc<dyn TableDirectory>,
        work_root: PathBuf,
    ) -> Self {
        Self {
            worker,
            serving,
            tables,
            work_root,
        }
    }

    /// Runs the job; the scratch directory is removed whatever happens.
    pub async fn execute(
        &self,
        job: &ClaimedJob,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> JobOutcome {
        let work_dir = self
            .work_root
            .join(format!("job-{}-{}", job.job_id, job.attempt));
        progress.report(&job.job_id, "running", -1.0);
        let result = match job.spec.kind {
            JobKind::Sql => self.run_sql(job, &work_dir, cancel).await,
            JobKind::ServeCopy => self.serve_copy(job, &work_dir, cancel, progress).await,
        };
        self.worker.discard(&work_dir).await;
        match result {
            Ok(summary) => JobOutcome::Succeeded { summary },
            Err(StepFailure(outcome)) => outcome,
        }
    }

    async fn run_sql(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
    ) -> Result<serde_json::Value, StepFailure> {
        let run = SqlRun {
            catalog: job.spec.catalog.clone(),
            sql: job.spec.sql.clone(),
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
        };
        let report = self.worker.run_sql(&run, cancel).await?;
        Ok(json!({
            "kind": "sql",
            "attempts": report.attempts,
            "row_counts": report.row_counts,
        }))
    }

    async fn serve_copy(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<serde_json::Value, StepFailure> {
        let (copy, workspace) = checked_copy(job)?;
        let source_table_id = self
            .tables
            .table_id(&copy.source_table, &job.spec.catalog_token)
            .await
            .map_err(transient)?;
        let run = self.export_run(job, copy, work_dir);
        let export = self.worker.export(&run, cancel).await?;
        progress.report(&job.job_id, "exported", 0.5);
        let mut columns: Vec<ServingColumn> = Vec::new();
        for column in &export.columns {
            columns.push(serving_column(column).map_err(fatal)?);
        }
        let comment = MartComment {
            source_table_id,
            snapshot_id: copy.snapshot_id,
        };
        let load = MartLoad {
            workspace,
            table: copy.target_table.clone(),
            columns,
            parquet_path: run.parquet_path,
            comment: comment.to_json(),
            job_id: job.job_id.clone(),
        };
        let rows = self.publish(&load).await?;
        Ok(json!({
            "kind": "serve_copy",
            "mart_id": copy.mart_id,
            "database": load.workspace.database,
            "table": load.table,
            "snapshot_id": copy.snapshot_id,
            "rows": rows,
        }))
    }

    fn export_run(
        &self,
        job: &ClaimedJob,
        copy: &ServeCopy,
        work_dir: &std::path::Path,
    ) -> ExportRun {
        ExportRun {
            catalog: job.spec.catalog.clone(),
            source_table: copy.source_table.clone(),
            snapshot_id: copy.snapshot_id,
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
            parquet_path: work_dir.join("mart.parquet"),
        }
    }

    async fn publish(&self, load: &MartLoad) -> Result<u64, StepFailure> {
        self.serving
            .ensure_workspace(&load.workspace)
            .await
            .map_err(transient)?;
        self.serving.replace_mart(load).await.map_err(transient)
    }
}

/// The ServeCopy of a job, after the naming rules.
fn checked_copy(job: &ClaimedJob) -> Result<(&ServeCopy, WorkspaceDatabase), StepFailure> {
    let copy = job
        .spec
        .serve_copy
        .as_ref()
        .ok_or_else(|| fatal("serve_copy job carries no ServeCopy"))?;
    let workspace = WorkspaceDatabase::for_workspace(&job.spec.workspace_id).map_err(fatal)?;
    check_table_name(&copy.target_table).map_err(fatal)?;
    Ok((copy, workspace))
}
