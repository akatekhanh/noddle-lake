//! A claimed job as the agent sees it (agent.proto JobSpec, business-spec
//! state_machine), and what running it produced.

use serde_json::Value;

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
}

impl JobKind {
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "sql" => Some(Self::Sql),
            "serve_copy" => Some(Self::ServeCopy),
            "sync_table" => Some(Self::SyncTable),
            "change_feed" => Some(Self::ChangeFeed),
            "oltp_provision" => Some(Self::OltpProvision),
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
        }
    }

    /// Every kind this agent knows.
    pub fn all() -> [Self; 5] {
        [
            Self::Sql,
            Self::ServeCopy,
            Self::SyncTable,
            Self::ChangeFeed,
            Self::OltpProvision,
        ]
    }

    /// Kinds that need an OLTP Postgres server configured on the agent.
    pub fn needs_oltp(self) -> bool {
        matches!(
            self,
            Self::SyncTable | Self::ChangeFeed | Self::OltpProvision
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
    fn token_never_prints() {
        let token = CatalogToken::new("job:secret-value");
        assert!(!format!("{token:?}").contains("secret"));
    }
}
