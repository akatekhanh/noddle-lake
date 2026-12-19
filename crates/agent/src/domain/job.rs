//! A claimed job as the agent sees it (agent.proto JobSpec, business-spec
//! state_machine), and what running it produced.

use serde_json::Value;

pub use super::system::{SystemColumn, SystemExport};

/// The kinds of work this agent can run (agent.proto JobOffer.kind).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    /// Run SQL in a DuckDB worker as the job's run-as principal.
    Sql,
    /// Copy one lake table at a pinned snapshot into the serving engine.
    ServeCopy,
    /// Copy one lake table at a pinned snapshot into an OLTP Postgres table.
    SyncTable,
    /// Apply committed OLTP Postgres changes to a lake table.
    ChangeFeed,
    /// Create or drop the Postgres database behind a database instance.
    OltpProvision,
    /// Stop or start a database instance's database (phase 8; claimed
    /// through an oltp_provision offer).
    OltpState,
    /// Dump a database instance's database into backup storage (phase 8).
    OltpBackup,
    /// Merge a batch of the platform's own records into a system table.
    SystemExport,
    /// Rebuild a vector index table from its source (phase 10; spec as
    /// JSON in JobSpec.sql until agent.proto has a message).
    VectorSync,
    /// Append Kafka-protocol topics to a bronze table (ADR-031).
    StreamIngest,
    /// Remove a purged account's workspace from this data plane: its
    /// managed storage prefixes and its serving database (ADR-039).
    WorkspacePurge,
    /// Score an evaluation dataset through the AI gateway and write the
    /// run's result table (phase 17; spec as JSON in JobSpec.sql).
    Evaluation,
}

impl JobKind {
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "sql" => Some(Self::Sql),
            "serve_copy" => Some(Self::ServeCopy),
            "sync_table" => Some(Self::SyncTable),
            "change_feed" => Some(Self::ChangeFeed),
            "oltp_provision" => Some(Self::OltpProvision),
            "oltp_state" => Some(Self::OltpState),
            "oltp_backup" => Some(Self::OltpBackup),
            "system_export" => Some(Self::SystemExport),
            "vector_sync" => Some(Self::VectorSync),
            "stream_ingest" => Some(Self::StreamIngest),
            "workspace_purge" => Some(Self::WorkspacePurge),
            "evaluation" => Some(Self::Evaluation),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sql => "sql",
            Self::ServeCopy => "serve_copy",
            Self::SyncTable => "sync_table",
            Self::ChangeFeed => "change_feed",
            Self::OltpProvision => "oltp_provision",
            Self::OltpState => "oltp_state",
            Self::OltpBackup => "oltp_backup",
            Self::SystemExport => "system_export",
            Self::VectorSync => "vector_sync",
            Self::StreamIngest => "stream_ingest",
            Self::WorkspacePurge => "workspace_purge",
            Self::Evaluation => "evaluation",
        }
    }

    /// Every kind this agent knows.
    pub fn all() -> [Self; 12] {
        [
            Self::Sql,
            Self::ServeCopy,
            Self::SyncTable,
            Self::ChangeFeed,
            Self::OltpProvision,
            Self::OltpState,
            Self::OltpBackup,
            Self::SystemExport,
            Self::VectorSync,
            Self::StreamIngest,
            Self::WorkspacePurge,
            Self::Evaluation,
        ]
    }

    /// Kinds that need an OLTP Postgres server configured on the agent.
    pub fn needs_oltp(self) -> bool {
        matches!(
            self,
            Self::SyncTable
                | Self::ChangeFeed
                | Self::OltpProvision
                | Self::OltpState
                | Self::OltpBackup
        )
    }
}

/// The short-lived catalog token of a job (`job:<token>`): passed through to
/// the worker unchanged and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct CatalogToken(String);

impl CatalogToken {
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for CatalogToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CatalogToken(<redacted>)")
    }
}

/// agent.proto ServeCopy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServeCopy {
    pub mart_id: String,
    /// `catalog.schema.table`
    pub source_table: String,
    pub snapshot_id: i64,
    pub target_table: String,
}

/// agent.proto SyncTable: a lake table copied into Postgres at a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncTable {
    pub synced_table_id: String,
    /// `catalog.schema.table`
    pub source_table: String,
    pub snapshot_id: i64,
    /// Postgres database of the instance.
    pub database: String,
    /// Postgres `schema.table`
    pub target_table: String,
    /// Drop `target_table` instead of copying (the synced table was deleted).
    pub drop: bool,
}

/// agent.proto ChangeFeed: Postgres changes applied to a lake table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeFeed {
    pub change_feed_id: String,
    pub database: String,
    /// Postgres `schema.table`, with a primary key.
    pub source_table: String,
    /// `catalog.schema.table`
    pub target_table: String,
    pub slot_name: String,
    /// Drop the slot and publication instead of applying (the feed was deleted).
    pub drop: bool,
    /// Copy the source's existing rows first, once per slot (AC-OLTP-04).
    pub backfill: bool,
}

/// agent.proto OltpProvision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OltpProvision {
    pub database: String,
    pub drop: bool,
    /// Kind `oltp_backup`: the backup (= its dump job's id) to write, or
    /// with `drop` the one to delete; empty for every other kind.
    pub backup_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobSpec {
    pub kind: JobKind,
    pub run_as: String,
    pub workspace_id: String,
    pub catalog: String,
    pub sql: String,
    pub serve_copy: Option<ServeCopy>,
    pub catalog_token: CatalogToken,
    pub sync_table: Option<SyncTable>,
    pub change_feed: Option<ChangeFeed>,
    pub oltp_provision: Option<OltpProvision>,
    pub system_export: Option<SystemExport>,
    /// The compute the job runs on; None for a job queued before phase 6.
    pub compute: Option<ComputeSpec>,
    /// agent.proto VectorSyncSpec (kind vector_sync, phase 10).
    pub vector_sync: Option<super::vector::VectorSync>,
    /// agent.proto StreamIngestSpec (kind stream_ingest, ADR-031).
    pub stream_ingest: Option<super::stream::StreamIngest>,
    /// agent.proto WorkspacePurge (kind workspace_purge, ADR-039).
    pub workspace_purge: Option<super::purge::WorkspacePurgeSpec>,
    /// agent.proto AiAccess (kind sql calling AI functions, phase 14).
    pub ai: Option<super::ai::AiAccess>,
}

impl JobSpec {
    /// The limits and tag of this job's worker processes.
    pub fn limits(&self) -> WorkerLimits {
        let Some(c) = &self.compute else {
            return WorkerLimits::default();
        };
        WorkerLimits {
            threads: (c.threads > 0).then_some(c.threads),
            memory_gb: (c.memory_gb > 0).then_some(c.memory_gb),
            label: Some(format!(
                "workspace={} compute={}",
                self.workspace_id, c.compute_id
            )),
        }
    }
}

/// agent.proto ComputeSpec: the compute a job runs on and its size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeSpec {
    pub compute_id: String,
    /// "duckdb", "spark" or "trino"; this agent runs DuckDB only.
    pub engine: String,
    pub size: String,
    pub threads: u32,
    pub memory_gb: u32,
}

/// What a worker process of a job is limited to (business-spec
/// compute.sizes), and how it is tagged: every job gets its own process,
/// never shared across workspaces or accounts (ADR-025).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerLimits {
    /// DuckDB `threads`; None keeps the worker's default.
    pub threads: Option<u32>,
    /// DuckDB `memory_limit` in GB; None keeps the worker's default.
    pub memory_gb: Option<u32>,
    /// Shown in the worker's logs (`workspace=<id> compute=<id>`).
    pub label: Option<String>,
}

/// A job this agent won (ClaimResult.granted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimedJob {
    pub job_id: String,
    pub attempt: u32,
    pub spec: JobSpec,
}

/// How a job ended on this agent.
#[derive(Clone, Debug, PartialEq)]
pub enum JobOutcome {
    /// `summary` is small and holds no row values (P-BOUNDARY-01).
    Succeeded { summary: Value },
    /// `error` names what failed, never a row value (M2 stays here).
    Failed { error: String, retryable: bool },
    /// Cancelled by the control plane: nothing is reported back.
    Cancelled,
}

impl JobOutcome {
    pub fn failed(error: impl Into<String>, retryable: bool) -> Self {
        Self::Failed {
            error: error.into(),
            retryable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip() {
        for kind in JobKind::all() {
            assert_eq!(JobKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(JobKind::parse("transform"), None);
    }

    #[test]
    fn compute_specs_become_worker_limits() {
        let mut spec = JobSpec {
            kind: JobKind::Sql,
            run_as: "alice".into(),
            workspace_id: "ws".into(),
            catalog: "c".into(),
            sql: "SELECT 1".into(),
            serve_copy: None,
            catalog_token: CatalogToken::new("t"),
            sync_table: None,
            change_feed: None,
            oltp_provision: None,
            system_export: None,
            compute: None,
            vector_sync: None,
            stream_ingest: None,
            workspace_purge: None,
            ai: None,
        };
        assert_eq!(spec.limits(), WorkerLimits::default());
        spec.compute = Some(ComputeSpec {
            compute_id: "c1".into(),
            engine: "duckdb".into(),
            size: "Small".into(),
            threads: 8,
            memory_gb: 16,
        });
        let limits = spec.limits();
        assert_eq!((limits.threads, limits.memory_gb), (Some(8), Some(16)));
        assert_eq!(limits.label.as_deref(), Some("workspace=ws compute=c1"));
    }

    #[test]
    fn token_never_prints() {
        let token = CatalogToken::new("job:secret-value");
        assert!(!format!("{token:?}").contains("secret"));
    }
}
