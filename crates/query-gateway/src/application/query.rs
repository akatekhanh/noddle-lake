//! runServingQuery: data token -> checked SELECT -> OpenFGA (MEMBER of the
//! workspace) -> resolvePolicies with the same token (SELECT on every mart's
//! source table, and the caller's compiled row filters and column masks) ->
//! the policy rewrite -> ClickHouse as the workspace's read-only user
//! (x-authz: check workspace MEMBER, check table SELECT).

use crate::domain::mart::{MartSource, WorkspaceDatabase};
use crate::domain::rewrite::{MartRewrite, rewrite};
use crate::domain::sql::{self, ServingQuery, SqlError};
use crate::domain::token::{self, TokenError};
use crate::ports::{
    Authorizer, AuthzError, EngineError, PolicyError, PolicySource, QueryResult, ResolvedTable,
    ServingEngine,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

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
            SqlError::Policy(_) => Self::Unavailable(e.to_string()),
            other => Self::Invalid(other.to_string()),
        }
    }
}

impl From<AuthzError> for QueryError {
    fn from(e: AuthzError) -> Self {
        Self::Unavailable(e.to_string())
    }
}

impl From<PolicyError> for QueryError {
    fn from(e: PolicyError) -> Self {
        match e {
            PolicyError::Unauthenticated(m) => Self::Unauthenticated(m),
            PolicyError::PermissionDenied(m) => Self::PermissionDenied(m),
            PolicyError::Unavailable(_) => Self::Unavailable(e.to_string()),
        }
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
    policies: Arc<dyn PolicySource>,
    engine: Arc<dyn ServingEngine>,
}

impl QueryService {
    pub fn new(
        token_key: Vec<u8>,
        authorizer: Arc<dyn Authorizer>,
        policies: Arc<dyn PolicySource>,
        engine: Arc<dyn ServingEngine>,
    ) -> Self {
        Self {
            token_key,
            authorizer,
            policies,
            engine,
        }
    }

    /// Runs the query for the token's principal; `now` is unix seconds.
    pub async fn run(&self, request: &QueryRequest, now: i64) -> Result<QueryResult, QueryError> {
        let claims = token::verify(&self.token_key, &request.token, now)?;
        let max_rows = checked_max_rows(request.max_rows)?;
        let workspace = WorkspaceDatabase::for_workspace(claims.ws);
        let mut query = sql::parse(&request.sql, &workspace.database)?;
        if !self.authorizer.is_member(claims.sub, claims.ws).await? {
            return Err(QueryError::PermissionDenied(
                "PERMISSION_DENIED: you are not a member of this workspace.".into(),
            ));
        }
        let names: Vec<String> = query.tables.iter().cloned().collect();
        let sources = self.engine.mart_sources(&workspace, &names).await?;
        check_names(&query, &sources)?;
        let rules = self.governed(request, &workspace, &sources).await?;
        rewrite(&mut query.statement, &workspace.database, &rules)?;
        let sql = sql::render(&query.statement)?;
        Ok(self.engine.run(&workspace, &sql, max_rows).await?)
    }

    /// The rewrite rule of every mart a policy changes for the caller, once
    /// the caller may SELECT every mart's source table.
    async fn governed(
        &self,
        request: &QueryRequest,
        workspace: &WorkspaceDatabase,
        sources: &BTreeMap<String, MartSource>,
    ) -> Result<BTreeMap<String, MartRewrite>, QueryError> {
        if sources.is_empty() {
            return Ok(BTreeMap::new());
        }
        let ids: BTreeSet<Uuid> = sources.values().map(|s| s.source_table_id).collect();
        let ids: Vec<Uuid> = ids.into_iter().collect();
        let resolved = self.policies.resolve(&request.token, &ids).await?;
        let by_id: BTreeMap<Uuid, &ResolvedTable> =
            resolved.iter().map(|t| (t.table_id, t)).collect();
        let mut restricted = BTreeMap::new();
        for (mart, source) in sources {
            let Some(table) = by_id.get(&source.source_table_id).filter(|t| t.select) else {
                return Err(QueryError::PermissionDenied(NO_SELECT.into()));
            };
            if table.row_filter.is_some() || !table.column_masks.is_empty() {
                restricted.insert(mart.clone(), *table);
            }
        }
        let marts: Vec<String> = restricted.keys().cloned().collect();
        let mut columns = self.engine.mart_columns(workspace, &marts).await?;
        let mut rules = BTreeMap::new();
        for (mart, table) in restricted {
            let rule = MartRewrite {
                columns: columns.remove(&mart).unwrap_or_default(),
                row_filter: table.row_filter.clone(),
                column_masks: table.column_masks.clone(),
            };
            rules.insert(mart, rule);
        }
        Ok(rules)
    }
}

/// Every referenced name is a mart or a CTE, and no CTE shadows a mart (the
/// rewrite would otherwise change what the name means).
fn check_names(
    query: &ServingQuery,
    sources: &BTreeMap<String, MartSource>,
) -> Result<(), QueryError> {
    for name in &query.tables {
        let is_mart = sources.contains_key(name);
        let is_cte = query.ctes.contains(name);
        if is_mart && is_cte {
            return Err(QueryError::Invalid(format!(
                "the CTE {name} has the name of a mart; rename it"
            )));
        }
        if !is_mart && !is_cte {
            return Err(QueryError::NotFound(format!(
                "NOT_FOUND: mart {name} does not exist."
            )));
        }
    }
    Ok(())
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
