//! The gateway's errors, as the HTTP adapter maps them (UC-style codes).

use lake_query_gateway::application::query::QueryError;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AiError {
    #[error("{0}")]
    Unauthenticated(String),
    #[error("{0}")]
    PermissionDenied(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    FailedPrecondition(String),
    /// A rate limit is used up (HTTP 429).
    #[error("{0}")]
    ResourceExhausted(String),
    /// A rate limit is used up; the second field is the seconds until it
    /// has room (HTTP 429 with Retry-After).
    #[error("{0}")]
    Limited(String, u64),
    /// A dependency (a model provider, the control plane, the query
    /// gateway) did not answer in time or is unreachable: 503
    /// TEMPORARILY_UNAVAILABLE. The text is for the log only.
    #[error("{0}")]
    Unavailable(String),
}

impl From<QueryError> for AiError {
    fn from(e: QueryError) -> Self {
        match e {
            QueryError::Unauthenticated(m) => Self::Unauthenticated(m),
            QueryError::PermissionDenied(m) => Self::PermissionDenied(m),
            QueryError::Invalid(m) => Self::Invalid(m),
            QueryError::NotFound(m) => Self::NotFound(m),
            QueryError::FailedPrecondition(m) => Self::FailedPrecondition(m),
            QueryError::Unavailable(m) => Self::Unavailable(m),
        }
    }
}
