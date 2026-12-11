//! Runs one claimed job to an outcome: SQL in a worker, a serve copy
//! (export the pinned snapshot, then swap it into the serving engine), or an
//! OLTP job (`application::oltp`). Everything that leaves through the outcome
//! is a count or a name.

use super::oltp::OltpJobs;
use crate::domain::job::{ClaimedJob, JobKind, JobOutcome, ServeCopy};
use crate::domain::serving::{
    MartComment, ServingColumn, WorkspaceDatabase, check_table_name, serving_column,
};
use crate::ports::{
    CancelSignal, ExportRun, FaultHook, MartLoad, NoFaults, ProgressSink, ServingStore, SqlRun,
    TableDirectory, Worker, WorkerError, WorkerErrorKind,
};
use lake_oltp::ports::OltpProvider;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

pub struct JobExecutor {
    worker: Arc<dyn Worker>,
    serving: Arc<dyn ServingStore>,
    tables: Arc<dyn TableDirectory>,
    work_root: PathBuf,
    /// Set when the data plane has an OLTP server (OltpProvider, ADR-014).
    oltp: Option<Arc<dyn OltpProvider>>,
    faults: Arc<dyn FaultHook>,
}

/// A failed step, already phrased for the control plane.
pub(super) struct StepFailure(pub(super) JobOutcome);

impl From<WorkerError> for StepFailure {
    fn from(e: WorkerError) -> Self {
        let retryable = !matches!(e.kind, WorkerErrorKind::Failed);
        match e.kind {
            WorkerErrorKind::Cancelled => Self(JobOutcome::Cancelled),
            _ => Self(JobOutcome::failed(e.to_string(), retryable)),
        }
    }
}

pub(super) fn fatal(error: impl std::fmt::Display) -> StepFailure {
    StepFailure(JobOutcome::failed(error.to_string(), false))
}

pub(super) fn transient(error: impl std::fmt::Display) -> StepFailure {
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
            oltp: None,
            faults: Arc::new(NoFaults),
        }
    }

    /// Lets this executor run sync_table, change_feed and oltp_provision jobs.
    pub fn with_oltp(mut self, provider: Arc<dyn OltpProvider>) -> Self {
        self.oltp = Some(provider);
        self
    }

    /// Test hooks (e2e crash simulation).
    pub fn with_faults(mut self, faults: Arc<dyn FaultHook>) -> Self {
        self.faults = faults;
        self
    }

    /// The job kinds this executor can run, announced in Hello.
    pub fn kinds(&self) -> Vec<JobKind> {
        JobKind::all()
            .into_iter()
            .filter(|k| self.oltp.is_some() || !k.needs_oltp())
            .collect()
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
            JobKind::SyncTable | JobKind::ChangeFeed | JobKind::OltpProvision => {
                self.run_oltp(job, &work_dir, cancel, progress).await
            }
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
            statements: vec![job.spec.sql.clone()],
            transaction: false,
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
            parquet_path: run.path,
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
            path: work_dir.join("mart.parquet"),
        }
    }

    async fn run_oltp(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<serde_json::Value, StepFailure> {
        let provider = self
            .oltp
            .as_deref()
            .ok_or_else(|| transient("this agent has no OLTP server configured"))?;
        let jobs = OltpJobs {
            worker: self.worker.as_ref(),
            tables: self.tables.as_ref(),
            provider,
            faults: self.faults.as_ref(),
        };
        match job.spec.kind {
            JobKind::SyncTable => jobs.sync_table(job, work_dir, cancel, progress).await,
            JobKind::ChangeFeed => jobs.change_feed(job, work_dir, cancel).await,
            _ => jobs.provision(job).await,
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
