//! What the query service needs: an authorizer, the policy layer and a
//! serving engine; `warehouse` holds what the statement and credential
//! services need besides.

pub mod foreign;
pub mod secrets;
pub mod warehouse;

use crate::domain::mart::{MartSource, WorkspaceDatabase};
use crate::domain::policy::PolicyExpr;
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("authorization store: {0}")]
pub struct AuthzError(pub String);

/// Which OpenFGA store a check runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreRef<'a> {
    /// An account's store, by id (from a phase-5 data token).
    Id(&'a str),
    /// The bootstrap account's store, by its configured name
    /// (LAKE_OPENFGA_STORE), for tokens without account claims.
    Bootstrap,
}

/// OpenFGA, asked directly by the data plane (P-AUTHZ-01). Each account has
/// its own store (ADR-024); every check names it.
#[async_trait::async_trait]
pub trait Authorizer: Send + Sync {
    /// Is the principal a MEMBER of the workspace, in the account's store?
    async fn is_member(
        &self,
        store: StoreRef<'_>,
        principal: Uuid,
        workspace: Uuid,
    ) -> Result<bool, AuthzError>;
    /// Does the principal, calling from the workspace (`caller`: principal,
    /// workspace), hold `relation` on `object` (e.g. `can_use` on
    /// `compute:<id>`)?
    async fn holds(
        &self,
        store: StoreRef<'_>,
        caller: (Uuid, Uuid),
        relation: &str,
        object: &str,
    ) -> Result<bool, AuthzError>;
}

/// One table of a resolvePolicies answer.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTable {
    pub table_id: Uuid,
    /// Whether the caller may SELECT the table.
    pub select: bool,
    /// None when no filter limits the caller.
    pub row_filter: Option<PolicyExpr>,
    /// Masks that change a column for the caller.
    pub column_masks: BTreeMap<String, PolicyExpr>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PolicyError {
    /// The policy layer refused the data token.
    #[error("{0}")]
    Unauthenticated(String),
    /// The policy layer denied the call (e.g. not a workspace member).
    #[error("{0}")]
    PermissionDenied(String),
    #[error("policy layer unavailable: {0}")]
    Unavailable(String),
}

/// The metastore's policy layer, asked per query with the caller's data
/// token (resolvePolicies); answers are never cached.
#[async_trait::async_trait]
pub trait PolicySource: Send + Sync {
    /// SELECT and compiled policies for each table, in input order.
    async fn resolve(
        &self,
        data_token: &str,
        table_ids: &[Uuid],
    ) -> Result<Vec<ResolvedTable>, PolicyError>;
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EngineError {
    /// The workspace has no serving user yet (nothing was ever served).
    #[error("nothing is served in this workspace yet")]
    NoReader,
    /// The engine refused the query; the text holds no credential.
    #[error("{0}")]
    Query(String),
    #[error("serving engine unavailable: {0}")]
    Unavailable(String),
}

/// Rows of one serving query.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryResult {
    /// (name, type) per column.
    pub columns: Vec<(String, String)>,
    pub rows: Vec<Vec<Value>>,
    /// True when more rows matched than `max_rows`.
    pub truncated: bool,
}

/// ClickHouse, always as the workspace's read-only user.
#[async_trait::async_trait]
pub trait ServingEngine: Send + Sync {
    /// The marts among `tables`, with their source; other names are absent.
    async fn mart_sources(
        &self,
        workspace: &WorkspaceDatabase,
        tables: &[String],
    ) -> Result<BTreeMap<String, MartSource>, EngineError>;
    /// The columns of each mart in `marts`, in table order.
    async fn mart_columns(
        &self,
        workspace: &WorkspaceDatabase,
        marts: &[String],
    ) -> Result<BTreeMap<String, Vec<String>>, EngineError>;
    /// Runs a checked SELECT and returns at most `max_rows` rows.
    async fn run(
        &self,
        workspace: &WorkspaceDatabase,
        sql: &str,
        max_rows: u32,
    ) -> Result<QueryResult, EngineError>;
}
