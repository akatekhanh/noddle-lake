//! What the application needs from the outside world. Adapters implement
//! these; tests use in-memory fakes.

pub mod broker;
pub mod purge;

pub use broker::{Broker, BrokerError, BrokerSession, ConnectionSecrets};

use crate::domain::ai::{AiAccess, AiUsage};
use crate::domain::job::{CatalogToken, WorkerLimits};
use crate::domain::serving::{ServingColumn, SourceColumn, WorkspaceDatabase};
use std::path::PathBuf;

/// Flips to `true` when the control plane cancels the job.
pub type CancelSignal = tokio::sync::watch::Receiver<bool>;

/// SQL to run in a fresh, locked-down DuckDB worker as the job's principal.
#[derive(Clone, Debug)]
pub struct SqlRun {
    pub catalog: String,
    pub statements: Vec<String>,
    /// One transaction around every statement: one Iceberg commit.
    pub transaction: bool,
    pub token: CatalogToken,
    /// Spill and scratch space for this job only.
    pub work_dir: PathBuf,
    /// The job's compute size and tag.
    pub limits: WorkerLimits,
}

/// What a sql run that may call AI functions adds (phase 14): the job's
/// AI access, and where the worker's AI counts go as they arrive.
#[derive(Clone, Debug)]
pub struct AiRun {
    pub access: AiAccess,
    pub events: tokio::sync::mpsc::UnboundedSender<AiUsage>,
}

/// A snapshot-pinned export of one lake table to a local file: Parquet, or
/// CSV (no header, NULL as `\N`) when `path` ends in `.csv`.
#[derive(Clone, Debug)]
pub struct ExportRun {
    pub catalog: String,
    /// `catalog.schema.table`
    pub source_table: String,
    pub snapshot_id: i64,
    pub token: CatalogToken,
    pub work_dir: PathBuf,
    pub path: PathBuf,
    /// The job's compute size and tag.
    pub limits: WorkerLimits,
}

/// Read a lake table's columns and `noddle.*` table properties.
#[derive(Clone, Debug)]
pub struct DescribeRun {
    pub catalog: String,
    /// Statements from `domain::feed::describe_statements`.
    pub statements: Vec<String>,
    pub token: CatalogToken,
    pub work_dir: PathBuf,
}

/// Schema and properties of a lake table: metadata only, never rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TargetState {
    pub columns: Vec<SourceColumn>,
    pub properties: std::collections::BTreeMap<String, String>,
}

/// Counts only: never row values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlReport {
    pub attempts: u32,
    /// Rows each statement returned, in order.
    pub row_counts: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportReport {
    pub columns: Vec<SourceColumn>,
    pub row_count: u64,
}

/// Why a worker run ended without success. `category` is the engine's error
/// class (e.g. "Catalog Error"), never the message, which may quote values.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{kind:?}: {category}")]
pub struct WorkerError {
    pub kind: WorkerErrorKind,
    pub category: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerErrorKind {
    /// Lost an Iceberg commit race after the worker's own retries.
    CommitConflict,
    /// The engine or a service it called failed in a way a later attempt
    /// may not (a commit DuckDB could not complete, a catalog timeout):
    /// retryable, so the control plane uses the job's remaining attempts.
    Transient,
    /// The job's SQL failed.
    Failed,
    /// The session could not be set up (catalog, extensions, credentials).
    Session,
    /// The worker process could not start or died.
    Crashed,
    /// Killed because the job was cancelled.
    Cancelled,
}

/// Runs lake-worker processes.
#[async_trait::async_trait]
pub trait Worker: Send + Sync {
    /// Runs `run.sql` and reports how many rows each statement returned.
    async fn run_sql(&self, run: &SqlRun, cancel: CancelSignal) -> Result<SqlReport, WorkerError>;
    /// `run_sql` with AI functions reaching the data plane's AI gateway as
    /// the job's principal; the worker's AI counts go to `ai.events`. A
    /// worker without AI support runs it as plain SQL.
    async fn run_sql_ai(
        &self,
        run: &SqlRun,
        _ai: &AiRun,
        cancel: CancelSignal,
    ) -> Result<SqlReport, WorkerError> {
        self.run_sql(run, cancel).await
    }
    /// An evaluation run (phase 17): `run.statements` holds the spec; the
    /// worker reaches the AI gateway as the job's principal and answers
    /// the job summary (counts only). A worker without it refuses.
    async fn run_evaluation(
        &self,
        _run: &SqlRun,
        _ai: &AiRun,
        _cancel: CancelSignal,
    ) -> Result<serde_json::Value, WorkerError> {
        Err(WorkerError {
            kind: WorkerErrorKind::Failed,
            category: "this worker cannot run evaluation jobs".into(),
        })
    }
    /// Writes the table at `run.snapshot_id` to `run.path`.
    async fn export(
        &self,
        run: &ExportRun,
        cancel: CancelSignal,
    ) -> Result<ExportReport, WorkerError>;
    /// Reads a table's columns and `noddle.*` properties.
    async fn describe(
        &self,
        run: &DescribeRun,
        cancel: CancelSignal,
    ) -> Result<TargetState, WorkerError>;
    /// Removes a job's scratch space (spill files, the exported Parquet).
    async fn discard(&self, work_dir: &std::path::Path);
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("serving engine: {0}")]
pub struct ServingError(pub String);

/// One snapshot of a mart, ready to replace the serving table atomically.
#[derive(Clone, Debug)]
pub struct MartLoad {
    pub workspace: WorkspaceDatabase,
    pub table: String,
    pub columns: Vec<ServingColumn>,
    pub parquet_path: PathBuf,
    /// Table COMMENT (MartComment JSON).
    pub comment: String,
    /// Makes the staging table name unique to this job.
    pub job_id: String,
}

/// The serving engine (ClickHouse).
#[async_trait::async_trait]
pub trait ServingStore: Send + Sync {
    /// Creates the workspace database and its read-only user when missing.
    /// The user's password stays in the data plane.
    async fn ensure_workspace(&self, workspace: &WorkspaceDatabase) -> Result<(), ServingError>;
    /// Loads the Parquet file and swaps it in as `load.table`; returns rows loaded.
    async fn replace_mart(&self, load: &MartLoad) -> Result<u64, ServingError>;
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("catalog lookup: {0}")]
pub struct DirectoryError(pub String);

/// The metastore's view of tables, asked as the job's principal.
#[async_trait::async_trait]
pub trait TableDirectory: Send + Sync {
    /// The table id of `catalog.schema.table`.
    async fn table_id(
        &self,
        full_name: &str,
        token: &CatalogToken,
    ) -> Result<String, DirectoryError>;
}

/// Test hooks at the points a crash matters (e2e only; production wires none).
pub trait FaultHook: Send + Sync {
    /// A change feed's lake commit succeeded and its slot has not advanced yet.
    fn after_lake_commit(&self);
    /// How long a backfill waits once its slot exists and after each batch
    /// commit, so a test can change the source meanwhile.
    fn backfill_pause(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

/// The production hook: does nothing.
pub struct NoFaults;

impl FaultHook for NoFaults {
    fn after_lake_commit(&self) {}
}

/// Where progress of a running job goes (JobProgress on the stream).
pub trait ProgressSink: Send + Sync {
    /// `fraction` is 0..1, or negative when unknown.
    fn report(&self, job_id: &str, message: &str, fraction: f64);
    /// A sql job's AI function counts so far (JobProgress.ai, phase 14).
    fn ai_usage(&self, _job_id: &str, _usage: AiUsage) {}
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("storage: {0}")]
pub struct StorageError(pub String);

/// Short-lived storage credentials minted in the data plane (hybrid).
#[derive(Clone, PartialEq, Eq)]
pub struct MintedCredential {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
    pub expires_at_unix_ms: i64,
    pub endpoint: String,
    pub region: String,
}

impl std::fmt::Debug for MintedCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MintedCredential")
            .field("access_key_id", &self.access_key_id)
            .field("expires_at_unix_ms", &self.expires_at_unix_ms)
            .finish_non_exhaustive()
    }
}

/// Mints prefix-scoped credentials for a verified grant (R-07: in hybrid
/// only the data plane holds an identity that can mint them).
#[async_trait::async_trait]
pub trait CredentialMinter: Send + Sync {
    /// Credentials for exactly the grant's prefix, access and lifetime.
    async fn mint(
        &self,
        grant: &crate::domain::grant::VerifiedGrant,
    ) -> Result<MintedCredential, StorageError>;
}

/// Iceberg metadata files the metastore relays over the stream (hybrid).
#[async_trait::async_trait]
pub trait MetadataFiles: Send + Sync {
    /// The bucket relayed locations must be in.
    fn bucket(&self) -> &str;
    /// Writes one metadata file (`s3://bucket/key`).
    async fn write(&self, location: &str, content: Vec<u8>) -> Result<(), StorageError>;
    /// Reads one metadata file.
    async fn read(&self, location: &str) -> Result<Vec<u8>, StorageError>;
}

/// Where database backups go (phase 8): the data plane's object storage
/// when the agent holds a storage identity, a directory otherwise. The
/// control plane never sees a backup's content.
#[async_trait::async_trait]
pub trait BackupStore: Send + Sync {
    /// Store the file at `file` under `key` (`oltp-backups/<ws>/<db>/<id>.sql`).
    async fn put(&self, key: &str, file: &std::path::Path) -> Result<(), StorageError>;
    /// Delete the backup under `key`; a missing one counts as deleted.
    async fn delete(&self, key: &str) -> Result<(), StorageError>;
}

/// Why an embeddings call failed. Never carries a text or the token.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("embedding: {message}")]
pub struct EmbedError {
    /// Worth a retry (gateway unreachable, rate limited, provider down).
    pub retryable: bool,
    pub message: String,
}

/// The AI gateway's embeddings, called as the job's run-as principal
/// (phase 10, vector_sync jobs).
#[async_trait::async_trait]
pub trait Embedder: Send + Sync {
    /// One vector per input, in input order, from serving endpoint `endpoint`.
    async fn embed(
        &self,
        endpoint: &str,
        token: &crate::domain::vector::DataToken,
        inputs: &[String],
    ) -> Result<Vec<Vec<f64>>, EmbedError>;
}

/// A run of payload-log lines of one workspace and where its files stand
/// once they are exported. Lines are M2: never printed.
pub struct SpoolBatch {
    pub lines: Vec<String>,
    pub marks: Vec<SpoolMark>,
}

/// One payload-log file read up to `offset` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpoolMark {
    pub workspace: uuid::Uuid,
    pub file: String,
    pub offset: u64,
}

/// The AI gateway's payload log in this data plane (phase 10,
/// ai.gateway_requests): read past what was exported, then mark it.
#[async_trait::async_trait]
pub trait PayloadSpool: Send + Sync {
    /// Up to `max_lines` complete lines of `workspace` not exported yet,
    /// oldest file first.
    async fn read(&self, workspace: uuid::Uuid, max_lines: usize) -> Result<SpoolBatch, String>;
    /// Remember that the lines up to each mark are in the table.
    async fn commit(&self, marks: &[SpoolMark]) -> Result<(), String>;
}

/// The query gateway's statement log in this data plane (query.history,
/// M2): finished statements with their text, one JSON line each.
#[async_trait::async_trait]
pub trait StatementArchive: Send + Sync {
    /// The lines that may describe one of `ids`, from the log files of
    /// statements that finished at or after `since_ms` (epoch ms). Lines are
    /// M2: never printed.
    async fn lines_of(
        &self,
        ids: &std::collections::BTreeSet<uuid::Uuid>,
        since_ms: i64,
    ) -> Result<Vec<String>, String>;
}

/// The data plane's statement log, written by this agent: one line per sql
/// job attempt (`domain::job_statement`), in the files the query.history
/// export reads (business-spec insights.query_history, AC-INS-01).
#[async_trait::async_trait]
pub trait StatementJournal: Send + Sync {
    /// Append one finished statement's line, filed by the UTC day of
    /// `finished_at_ms`. The line is M2: never printed.
    async fn append(&self, line: &str, finished_at_ms: i64) -> Result<(), String>;
}
