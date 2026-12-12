//! Application errors: one variant per business-spec error, plus commit
//! conflicts and internal failures. The HTTP adapter renders them per surface.
//!
//! Adapters report a dependency that did not answer in time or could not be
//! reached by wrapping [`DependencyUnavailable`] in their `anyhow::Error`;
//! the one conversion below turns it into TEMPORARILY_UNAVAILABLE wherever
//! the error surfaces.

use crate::domain::DomainError;

/// What was not found, so each surface can name it precisely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Metastore,
    Catalog,
    Schema,
    Table,
    Job,
    Workspace,
    Group,
    Mart,
    DatabaseInstance,
    SyncedTable,
    ChangeFeed,
    Compute,
    Account,
    DataPlane,
    Workflow,
    WorkflowRun,
    /// Any other object, named by its type (phase 9: volumes, users, secret scopes...).
    Object(&'static str),
}

/// One variant per business-spec error, plus commit conflicts and internal failures.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// No valid platform token (401).
    #[error("{0}")]
    Unauthenticated(String),
    #[error("{0}")]
    PermissionDenied(String),
    #[error("{1}")]
    NotFound(Missing, String),
    #[error("{0}")]
    AlreadyExists(String),
    #[error("{0}")]
    InvalidParameter(String),
    /// The object is in a state the operation does not allow (400 FAILED_PRECONDITION).
    #[error("{0}")]
    FailedPrecondition(String),
    /// A quota or rate limit of the account would be exceeded (429, tenancy.quotas).
    #[error("{0}")]
    ResourceExhausted(String),
    /// An optimistic commit failed a requirement or lost the race.
    #[error("{0}")]
    CommitConflict(String),
    /// A dependency (the authorization store, a data-plane gateway, a model
    /// provider) did not answer in time or is unreachable: 503
    /// TEMPORARILY_UNAVAILABLE, safe to retry. The detail goes to the log,
    /// never to the caller.
    #[error("temporarily unavailable: {0:#}")]
    Unavailable(anyhow::Error),
    #[error("internal error: {0:#}")]
    Internal(anyhow::Error),
}

/// The message every surface returns for [`AppError::Unavailable`].
pub const UNAVAILABLE_MESSAGE: &str =
    "TEMPORARILY_UNAVAILABLE: a service this request needs did not answer in time; retry shortly.";

/// Marks an `anyhow::Error` as a dependency outage: converting it into an
/// [`AppError`] gives [`AppError::Unavailable`] instead of `Internal`.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct DependencyUnavailable(pub String);

impl DependencyUnavailable {
    /// An `anyhow::Error` carrying this marker.
    pub fn error(detail: impl Into<String>) -> anyhow::Error {
        anyhow::Error::new(DependencyUnavailable(detail.into()))
    }

    /// Whether `e` or any error in its chain is a dependency outage.
    pub fn is_in(e: &anyhow::Error) -> bool {
        e.chain().any(|c| c.is::<DependencyUnavailable>())
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        if DependencyUnavailable::is_in(&e) {
            AppError::Unavailable(e)
        } else {
            AppError::Internal(e)
        }
    }
}

/// The result of every use case.
pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    /// NOT_FOUND naming what is missing.
    pub fn not_found(what: Missing, name: impl std::fmt::Display) -> Self {
        let kind = match what {
            Missing::Metastore => "metastore",
            Missing::Catalog => "catalog",
            Missing::Schema => "schema",
            Missing::Table => "table",
            Missing::Job => "job",
            Missing::Workspace => "workspace",
            Missing::Group => "group",
            Missing::Mart => "mart",
            Missing::DatabaseInstance => "database instance",
            Missing::SyncedTable => "synced table",
            Missing::ChangeFeed => "change feed",
            Missing::Compute => "compute",
            Missing::Account => "account",
            Missing::DataPlane => "data plane",
            Missing::Workflow => "workflow",
            Missing::WorkflowRun => "workflow run",
            Missing::Object(kind) => kind,
        };
        AppError::NotFound(what, format!("NOT_FOUND: {kind} {name} does not exist"))
    }

    /// INVALID_PARAMETER_VALUE with `msg`.
    pub fn invalid(msg: impl Into<String>) -> Self {
        AppError::InvalidParameter(msg.into())
    }

    /// An internal failure; details go to the log.
    pub fn internal(msg: impl Into<String>) -> Self {
        AppError::Internal(anyhow::anyhow!(msg.into()))
    }

    /// A dependency outage (TEMPORARILY_UNAVAILABLE); details go to the log.
    pub fn unavailable(detail: impl Into<String>) -> Self {
        AppError::Unavailable(DependencyUnavailable::error(detail))
    }
}

impl From<DomainError> for AppError {
    fn from(e: DomainError) -> Self {
        AppError::InvalidParameter(format!("INVALID_PARAMETER_VALUE: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn a_marked_outage_converts_to_unavailable_through_context() {
        let outage: anyhow::Result<()> = Err(DependencyUnavailable::error("check timed out"));
        let wrapped = outage.context("listing catalogs").unwrap_err();
        assert!(matches!(AppError::from(wrapped), AppError::Unavailable(_)));
        let other = anyhow::anyhow!("bad row");
        assert!(matches!(AppError::from(other), AppError::Internal(_)));
    }
}
