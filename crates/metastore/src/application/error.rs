//! Application errors: one variant per business-spec error, plus commit
//! conflicts and internal failures. The HTTP adapter renders them per surface.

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
}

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
    /// An optimistic commit failed a requirement or lost the race.
    #[error("{0}")]
    CommitConflict(String),
    #[error("internal error: {0:#}")]
    Internal(#[from] anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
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
        };
        AppError::NotFound(what, format!("NOT_FOUND: {kind} {name} does not exist"))
    }

    pub fn invalid(msg: impl Into<String>) -> Self {
        AppError::InvalidParameter(msg.into())
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        AppError::Internal(anyhow::anyhow!(msg.into()))
    }
}

impl From<DomainError> for AppError {
    fn from(e: DomainError) -> Self {
        AppError::InvalidParameter(format!("INVALID_PARAMETER_VALUE: {e}"))
    }
}

impl From<iceberg::Error> for AppError {
    fn from(e: iceberg::Error) -> Self {
        match e.kind() {
            iceberg::ErrorKind::CatalogCommitConflicts => AppError::CommitConflict(e.to_string()),
            iceberg::ErrorKind::TableNotFound => AppError::NotFound(Missing::Table, e.to_string()),
            iceberg::ErrorKind::DataInvalid
            | iceberg::ErrorKind::FeatureUnsupported
            | iceberg::ErrorKind::PreconditionFailed => AppError::InvalidParameter(e.to_string()),
            _ => AppError::Internal(e.into()),
        }
    }
}
