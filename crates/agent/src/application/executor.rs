//! Runs one claimed job to an outcome: SQL in a worker, a serve copy
//! (export the pinned snapshot, then swap it into the serving engine), a
//! system-table export, an OLTP job (`application::oltp`), a vector
//! index sync (`application::vector_sync`), a stream ingest
//! (`application::stream_ingest`) or a workspace purge
//! (`application::purge`). Everything that leaves through the outcome is a
//! count or a name.

use super::gateway_log::GatewayLog;
use super::oltp::OltpJobs;
use super::oltp_daily::DailyJobs;
use super::purge::PurgeJobs;
use super::query_log::QueryLog;
use super::stream_ingest::StreamJobs;
use super::vector_sync::VectorJobs;
use crate::domain::gateway_log::GATEWAY_TABLE;
use crate::domain::job::{ClaimedJob, JobKind, JobOutcome, ServeCopy};
use crate::domain::job_statement::{Attempt, statement_line};
use crate::domain::query_history::HISTORY_TABLE;
use crate::domain::serving::{
    MartComment, ServingColumn, WorkspaceDatabase, check_table_name, serving_column,
};
use crate::domain::system::{SYSTEM_PRINCIPAL, SystemBatch};
use crate::ports::{
    BackupStore, Broker, CancelSignal, ConnectionSecrets, Embedder, ExportRun, FaultHook, MartLoad,
    NoFaults, PayloadSpool, ProgressSink, ServingStore, SqlReport, SqlRun, StatementArchive,
    StatementJournal, TableDirectory, Worker, WorkerError, WorkerErrorKind,
};
use lake_oltp::ports::{DatabaseAdmin, OltpProvider};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

/// The alias lake-worker attaches the job's catalog as.
const ALIAS: &str = "lake";

pub struct JobExecutor {
    worker: Arc<dyn Worker>,
    serving: Arc<dyn ServingStore>,
    tables: Arc<dyn TableDirectory>,
    work_root: PathBuf,
    /// Set when the data plane has an OLTP server (OltpProvider, ADR-014).
    oltp: Option<Arc<dyn OltpProvider>>,
    /// Daily use of database instances: stop, start, backups (phase 8).
    daily: Option<(Arc<dyn DatabaseAdmin>, Arc<dyn BackupStore>)>,
    /// The AI gateway's embeddings: set, the agent runs vector_sync jobs.
    embedder: Option<Arc<dyn Embedder>>,
    /// The AI gateway's payload log (ai.gateway_requests exports).
    spool: Option<Arc<dyn PayloadSpool>>,
    /// The query gateway's statement log (query.history exports).
    archive: Option<Arc<dyn StatementArchive>>,
    /// The same log, written: sql job statements (AC-INS-01).
    journal: Option<Arc<dyn StatementJournal>>,
    /// Kafka-protocol brokers and the connection secrets (ADR-031): set,
    /// the agent runs stream_ingest jobs.
    stream: Option<(Arc<dyn Broker>, Arc<dyn ConnectionSecrets>)>,
    /// The plane's storage and serving engine: set, the agent runs
    /// workspace_purge jobs (ADR-039).
    purge: Option<PurgeJobs>,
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
            daily: None,
            embedder: None,
            spool: None,
            archive: None,
            journal: None,
            stream: None,
            purge: None,
            faults: Arc::new(NoFaults),
        }
    }

    /// Lets this executor run sync_table, change_feed and oltp_provision jobs.
    pub fn with_oltp(mut self, provider: Arc<dyn OltpProvider>) -> Self {
        self.oltp = Some(provider);
        self
    }

    /// Lets this executor stop, start and back up database instances.
    pub fn with_daily(
        mut self,
        admin: Arc<dyn DatabaseAdmin>,
        backups: Arc<dyn BackupStore>,
    ) -> Self {
        self.daily = Some((admin, backups));
        self
    }

    /// Lets this executor run vector_sync jobs (phase 10).
    pub fn with_embedder(mut self, embedder: Arc<dyn Embedder>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    /// Lets ai.gateway_requests exports read the AI gateway's payload log.
    pub fn with_spool(mut self, spool: Arc<dyn PayloadSpool>) -> Self {
        self.spool = Some(spool);
        self
    }

    /// Lets query.history exports read the query gateway's statement log.
    pub fn with_archive(mut self, archive: Arc<dyn StatementArchive>) -> Self {
        self.archive = Some(archive);
        self
    }

    /// Logs every sql job attempt's statement, text included, in the data
    /// plane's statement log, for system.query.history.
    pub fn with_journal(mut self, journal: Arc<dyn StatementJournal>) -> Self {
        self.journal = Some(journal);
        self
    }

    /// Lets this executor run stream_ingest jobs (ADR-031).
    pub fn with_broker(
        mut self,
        broker: Arc<dyn Broker>,
        secrets: Arc<dyn ConnectionSecrets>,
    ) -> Self {
        self.stream = Some((broker, secrets));
        self
    }

    /// Lets this executor run workspace_purge jobs (ADR-039).
    pub fn with_purge(mut self, purge: PurgeJobs) -> Self {
        self.purge = Some(purge);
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
            .filter(|k| match k {
                JobKind::OltpState | JobKind::OltpBackup => self.daily.is_some(),
                JobKind::VectorSync => self.embedder.is_some(),
                JobKind::StreamIngest => self.stream.is_some(),
                JobKind::WorkspacePurge => self.purge.is_some(),
                _ => self.oltp.is_some() || !k.needs_oltp(),
            })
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
            JobKind::Sql => self.run_sql(job, &work_dir, cancel, progress).await,
            JobKind::ServeCopy => self.serve_copy(job, &work_dir, cancel, progress).await,
            JobKind::SystemExport => self.system_export(job, &work_dir, cancel).await,
            JobKind::SyncTable | JobKind::ChangeFeed | JobKind::OltpProvision => {
                self.run_oltp(job, &work_dir, cancel, progress).await
            }
            JobKind::OltpState | JobKind::OltpBackup => self.run_daily(job, &work_dir).await,
            JobKind::VectorSync => self.vector_sync(job, &work_dir, cancel, progress).await,
            JobKind::StreamIngest => self.stream_ingest(job, &work_dir, cancel, progress).await,
            JobKind::Evaluation => {
                super::evaluation::run(self.worker.as_ref(), job, &work_dir, cancel).await
            }
            JobKind::WorkspacePurge => match &self.purge {
                Some(purge) => purge.run(job).await,
                None => Err(transient("this agent cannot run workspace_purge jobs")),
            },
        };
        self.worker.discard(&work_dir).await;
        match result {
            Ok(summary) => JobOutcome::Succeeded { summary },
            Err(StepFailure(outcome)) => outcome,
        }
    }

    /// The job's SQL in one worker run. The attempt is logged in the
    /// statement log (text included, data plane only); the summary stays
    /// M1: counts and times, which the control plane's history entry uses,
    /// plus the AI counts (`ai`) of a job calling AI functions.
    async fn run_sql(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<serde_json::Value, StepFailure> {
        let run = SqlRun {
            catalog: job.spec.catalog.clone(),
            statements: vec![job.spec.sql.clone()],
            transaction: false,
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
            limits: job.spec.limits(),
        };
        let started_at = now_ms();
        let (result, ai) = match &job.spec.ai {
            Some(access) => {
                let target = (job.job_id.as_str(), &run, access);
                super::ai_sql::run(self.worker.as_ref(), target, cancel, progress).await
            }
            None => (self.worker.run_sql(&run, cancel).await, None),
        };
        let finished_at = now_ms();
        self.log_statement(job, attempt_of(&result, started_at, finished_at))
            .await;
        let report = result?;
        let mut summary = json!({
            "kind": "sql",
            "attempts": report.attempts,
            "row_counts": report.row_counts,
            "started_at": started_at,
            "duration_ms": (finished_at - started_at).max(0),
        });
        if let Some(usage) = ai {
            summary["ai"] = usage.to_json();
        }
        Ok(summary)
    }

    /// Append the attempt's line; a log that cannot be written costs the
    /// history row, never the job.
    async fn log_statement(&self, job: &ClaimedJob, attempt: Attempt) {
        let (Some(journal), Some(line)) = (&self.journal, statement_line(job, &attempt)) else {
            return;
        };
        if let Err(e) = journal.append(&line, attempt.finished_at).await {
            tracing::warn!(job = %job.job_id, "the job's statement was not logged: {e}");
        }
    }

    /// One batch into a system table (business-spec system_catalog): the
    /// schema and table are created when missing (idempotent DDL, each its
    /// own commit, since DuckDB's Iceberg catalog does not reliably take DDL
    /// and DML in one transaction), then one MERGE on the key is the batch's
    /// one data commit. A lost commit race fails retryably (CommitConflict),
    /// and a replay merges the same rows again, changing nothing.
    async fn system_export(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
    ) -> Result<serde_json::Value, StepFailure> {
        let spec = job
            .spec
            .system_export
            .as_ref()
            .ok_or_else(|| fatal("system_export job carries no SystemExport"))?;
        if job.spec.run_as != SYSTEM_PRINCIPAL {
            return Err(fatal("system_export jobs run as the principal system only"));
        }
        if spec.table == HISTORY_TABLE {
            let log = QueryLog {
                worker: self.worker.as_ref(),
                archive: self.archive.as_deref(),
                alias: ALIAS,
            };
            return log.run(job, spec, work_dir, cancel).await;
        }
        if spec.table == GATEWAY_TABLE {
            let log = GatewayLog {
                worker: self.worker.as_ref(),
                spool: self.spool.as_deref(),
                alias: ALIAS,
            };
            return log.run(job, spec, work_dir, cancel).await;
        }
        let batch = SystemBatch::parse(spec).map_err(fatal)?;
        let run = SqlRun {
            catalog: job.spec.catalog.clone(),
            statements: batch.statements(ALIAS),
            transaction: false,
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
            limits: job.spec.limits(),
        };
        self.worker.run_sql(&run, cancel).await?;
        Ok(json!({ "rows": batch.row_count(), "table": batch.table_name() }))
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
            limits: job.spec.limits(),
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

    async fn run_daily(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
    ) -> Result<serde_json::Value, StepFailure> {
        let (admin, backups) = self
            .daily
            .as_ref()
            .ok_or_else(|| transient("this agent has no OLTP server configured"))?;
        let jobs = DailyJobs {
            admin: admin.as_ref(),
            backups: backups.as_ref(),
        };
        jobs.run(job, work_dir).await
    }

    async fn vector_sync(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<serde_json::Value, StepFailure> {
        let embedder = self
            .embedder
            .as_deref()
            .ok_or_else(|| transient("this agent has no AI gateway configured"))?;
        let jobs = VectorJobs {
            worker: self.worker.as_ref(),
            embedder,
        };
        jobs.run(job, work_dir, cancel, progress).await
    }

    async fn stream_ingest(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<serde_json::Value, StepFailure> {
        let (broker, secrets) = self
            .stream
            .as_ref()
            .ok_or_else(|| transient("this agent has no broker client configured"))?;
        let jobs = StreamJobs {
            worker: self.worker.as_ref(),
            broker: broker.as_ref(),
            secrets: secrets.as_ref(),
        };
        jobs.run(job, work_dir, cancel, progress).await
    }

    async fn publish(&self, load: &MartLoad) -> Result<u64, StepFailure> {
        self.serving
            .ensure_workspace(&load.workspace)
            .await
            .map_err(transient)?;
        self.serving.replace_mart(load).await.map_err(transient)
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// How a worker run ended, as a statement-log attempt.
fn attempt_of(
    result: &Result<SqlReport, WorkerError>,
    started_at: i64,
    finished_at: i64,
) -> Attempt {
    let (status, error, row_count) = match result {
        Ok(report) => {
            let rows = report
                .row_counts
                .iter()
                .map(|n| i64::try_from(*n).unwrap_or(i64::MAX));
            (
                "succeeded",
                None,
                Some(rows.fold(0_i64, i64::saturating_add)),
            )
        }
        Err(e) if e.kind == WorkerErrorKind::Cancelled => ("cancelled", None, None),
        Err(e) => ("failed", Some(e.to_string()), None),
    };
    Attempt {
        status,
        error,
        row_count,
        started_at,
        finished_at,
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
