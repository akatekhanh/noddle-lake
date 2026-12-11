//! What the application needs from the outside world. Adapters implement
//! these; tests use in-memory fakes.

use crate::domain::job::CatalogToken;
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
