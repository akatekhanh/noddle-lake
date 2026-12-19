//! runServingQuery: data token -> checked SELECT -> OpenFGA (MEMBER of the
//! workspace, in the token's account's store) -> resolvePolicies with the
//! same token (SELECT on every mart's source table, and the caller's
//! compiled row filters and column masks) -> the policy rewrite ->
//! ClickHouse as the workspace's read-only user (x-authz: check workspace
//! MEMBER, check table SELECT).
//!
//! Accounts (ADR-024): the account comes only from the signed token, and
//! everything after it - the OpenFGA store, the serving database and its
//! reader - is that token's workspace of that account. A gateway that
//! serves one account (a byoc deployment, a hybrid data plane) is pinned to
//! it and refuses every other account's token. Until the phase-5 metastore
//! names the account in every token, a gateway configured with the
//! bootstrap account's store accepts a token without account claims as
//! that account's; a pinned gateway never does.

use crate::domain::mart::{MartSource, WorkspaceDatabase};
use crate::domain::refusal::RefusedSecurable;
use crate::domain::rewrite::{MartRewrite, rewrite};
use crate::domain::sql::{self, ServingQuery, SqlError};
use crate::domain::token::{self, DataClaims, TokenAccount, TokenError};
use crate::ports::{
    Authorizer, AuthzError, EngineError, PolicyError, PolicySource, QueryResult, ResolvedTable,
    ServingEngine, StoreRef,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

pub const DEFAULT_MAX_ROWS: u32 = 1000;
pub const MAX_ROWS_CAP: u32 = 10_000;

/// business-spec flows.read_table user_message.
pub const NO_SELECT: &str = "PERMISSION_DENIED: you do not have SELECT on this table.";

/// A pinned gateway was handed another account's token.
pub const OTHER_ACCOUNT: &str = "PERMISSION_DENIED: this query gateway serves another account.";

/// A token without account claims where none is accepted.
pub const NO_ACCOUNT: &str = "the data token names no account";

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
    /// The target is not in a state that allows the call (a stopped instance).
    #[error("{0}")]
    FailedPrecondition(String),
    /// A dependency (the metastore, OpenFGA, an engine, a model provider)
    /// did not answer in time or is unreachable: 503 TEMPORARILY_UNAVAILABLE.
    /// The text is for the log; callers get UNAVAILABLE_MESSAGE.
    #[error("{0}")]
    Unavailable(String),
}

/// A QueryError with the securables it was about (openapi
/// ErrorResponse.details, G1): a refusal of SELECT on a named metric view
/// or foreign table. The message is unchanged; most errors carry none.
#[derive(Debug, PartialEq, Eq)]
pub struct DetailedError {
    pub error: QueryError,
    pub details: Vec<RefusedSecurable>,
}

impl DetailedError {
    /// NO_SELECT on `table`.
    pub fn no_select(table: &str) -> Self {
        Self {
            error: QueryError::PermissionDenied(NO_SELECT.into()),
            details: vec![RefusedSecurable::select_on(table)],
        }
    }
}

impl From<QueryError> for DetailedError {
    fn from(error: QueryError) -> Self {
        Self {
            error,
            details: vec![],
        }
    }
}

/// What a caller is told about any QueryError::Unavailable (business-spec
/// errors: details go to the log, never to the caller).
pub const UNAVAILABLE_MESSAGE: &str =
    "TEMPORARILY_UNAVAILABLE: a service this request needs did not answer in time; retry shortly.";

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
            // The engine's explanation of the query's own mistake, without
            // internal addresses (S3 paths, hosts) it may name.
            EngineError::Query(m) => Self::Invalid(crate::domain::engine_text::scrub(&m)),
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
    /// The only account served, when pinned.
    account: Option<Uuid>,
    /// Whether tokens without account claims are the bootstrap account's.
    bootstrap: bool,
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
            account: None,
            bootstrap: false,
        }
    }

    /// Accept tokens without account claims as the bootstrap account's
    /// (set when LAKE_OPENFGA_STORE names its store).
    pub fn with_bootstrap_account(mut self, accept: bool) -> Self {
        self.bootstrap = accept;
        self
    }

    /// Serve only this account's tokens (`LAKE_GATEWAY_ACCOUNT_ID`).
    pub fn pinned_to(mut self, account: Option<Uuid>) -> Self {
        self.account = account;
        self
    }

    /// Runs the query for the token's principal; `now` is unix seconds.
    pub async fn run(&self, request: &QueryRequest, now: i64) -> Result<QueryResult, QueryError> {
        let claims = token::verify(&self.token_key, &request.token, now)?;
        let store = self.store_for(&claims)?;
        let max_rows = checked_max_rows(request.max_rows)?;
        let workspace = WorkspaceDatabase::for_workspace(claims.ws);
        let mut query = sql::parse(&request.sql, &workspace.database)?;
        let member = self
            .authorizer
            .is_member(store, claims.sub, claims.ws)
            .await?;
        if !member {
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

    /// The OpenFGA store of the token's account, after the pin.
    fn store_for<'a>(&self, claims: &'a DataClaims) -> Result<StoreRef<'a>, QueryError> {
        match claims.account() {
            TokenAccount::Account { id, store } => match self.account {
                Some(pinned) if pinned != id => {
                    Err(QueryError::PermissionDenied(OTHER_ACCOUNT.into()))
                }
                _ => Ok(StoreRef::Id(store)),
            },
            // A pinned gateway (byoc, hybrid data plane) needs full tokens.
            TokenAccount::Bootstrap if self.account.is_some() => {
                Err(QueryError::PermissionDenied(OTHER_ACCOUNT.into()))
            }
            TokenAccount::Bootstrap if self.bootstrap => Ok(StoreRef::Bootstrap),
            TokenAccount::Bootstrap => Err(QueryError::Unauthenticated(NO_ACCOUNT.into())),
        }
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
