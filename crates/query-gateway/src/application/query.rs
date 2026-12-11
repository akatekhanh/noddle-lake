//! runServingQuery: data token -> checked SELECT -> OpenFGA (MEMBER of the
//! workspace, SELECT on every mart's source table) -> ClickHouse as the
//! workspace's read-only user (x-authz: check workspace MEMBER, check table SELECT).

use crate::domain::mart::WorkspaceDatabase;
use crate::domain::sql::{self, SqlError};
use crate::domain::token::{self, TokenError};
use crate::ports::{Authorizer, AuthzError, EngineError, QueryResult, ServingEngine};
use std::sync::Arc;

pub const DEFAULT_MAX_ROWS: u32 = 1000;
pub const MAX_ROWS_CAP: u32 = 10_000;

/// business-spec flows.read_table user_message.
pub const NO_SELECT: &str = "PERMISSION_DENIED: you do not have SELECT on this table.";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum QueryError {
    #[error("{0}")]
    Unauthenticated(String),
    #[error("{0}")]
    PermissionDenied(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Unavailable(String),
}

impl From<TokenError> for QueryError {
    fn from(e: TokenError) -> Self {
        Self::Unauthenticated(e.to_string())
    }
}

impl From<SqlError> for QueryError {
    fn from(e: SqlError) -> Self {
        match e {
            SqlError::OutsideWorkspace(_) => {
                Self::PermissionDenied(format!("PERMISSION_DENIED: {e}"))
            }
            other => Self::Invalid(other.to_string()),
        }
    }
}

impl From<AuthzError> for QueryError {
    fn from(e: AuthzError) -> Self {
        Self::Unavailable(e.to_string())
    }
}

impl From<EngineError> for QueryError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::NoReader => Self::NotFound(e.to_string()),
            EngineError::Query(m) => Self::Invalid(m),
            EngineError::Unavailable(_) => Self::Unavailable(e.to_string()),
        }
    }
}

/// One serving query as the HTTP adapter hands it over.
#[derive(Clone, Debug)]
pub struct QueryRequest {
    pub token: String,
    pub sql: String,
    pub max_rows: Option<u32>,
}

pub struct QueryService {
    token_key: Vec<u8>,
    authorizer: Arc<dyn Authorizer>,
    engine: Arc<dyn ServingEngine>,
}

impl QueryService {
    pub fn new(
        token_key: Vec<u8>,
        authorizer: Arc<dyn Authorizer>,
        engine: Arc<dyn ServingEngine>,
    ) -> Self {
        Self {
            token_key,
            authorizer,
            engine,
        }
    }

    /// Runs the query for the token's principal; `now` is unix seconds.
    pub async fn run(&self, request: &QueryRequest, now: i64) -> Result<QueryResult, QueryError> {
        let claims = token::verify(&self.token_key, &request.token, now)?;
        let max_rows = checked_max_rows(request.max_rows)?;
        let workspace = WorkspaceDatabase::for_workspace(claims.ws);
        let query = sql::parse(&request.sql, &workspace.database)?;
        if !self.authorizer.is_member(claims.sub, claims.ws).await? {
            return Err(QueryError::PermissionDenied(
                "PERMISSION_DENIED: you are not a member of this workspace.".into(),
            ));
        }
        let names: Vec<String> = query.tables.iter().cloned().collect();
        let sources = self.engine.mart_sources(&workspace, &names).await?;
        for name in &names {
            let Some(source) = sources.get(name) else {
                return Err(QueryError::NotFound(format!(
                    "NOT_FOUND: mart {name} does not exist."
                )));
            };
            let allowed = self
                .authorizer
                .can_select(claims.sub, claims.ws, source.source_table_id)
                .await?;
            if !allowed {
                return Err(QueryError::PermissionDenied(NO_SELECT.into()));
            }
        }
        Ok(self.engine.run(&workspace, &query.sql, max_rows).await?)
    }
}

fn checked_max_rows(requested: Option<u32>) -> Result<u32, QueryError> {
    match requested {
        None => Ok(DEFAULT_MAX_ROWS),
        Some(n) if (1..=MAX_ROWS_CAP).contains(&n) => Ok(n),
        Some(_) => Err(QueryError::Invalid(format!(
            "max_rows must be between 1 and {MAX_ROWS_CAP}"
        ))),
    }
}
