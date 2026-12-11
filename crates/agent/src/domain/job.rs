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
}

impl JobKind {
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "sql" => Some(Self::Sql),
            "serve_copy" => Some(Self::ServeCopy),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sql => "sql",
            Self::ServeCopy => "serve_copy",
        }
    }

    /// Capabilities announced in Hello.
    pub fn all() -> [Self; 2] {
        [Self::Sql, Self::ServeCopy]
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobSpec {
    pub kind: JobKind,
    pub run_as: String,
    pub workspace_id: String,
    pub catalog: String,
    pub sql: String,
    pub serve_copy: Option<ServeCopy>,
    pub catalog_token: CatalogToken,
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
