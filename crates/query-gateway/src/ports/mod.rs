//! What the query service needs: an authorizer and a serving engine.

use crate::domain::mart::{MartSource, WorkspaceDatabase};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("authorization store: {0}")]
pub struct AuthzError(pub String);

/// OpenFGA, asked directly by the data plane (P-AUTHZ-01).
#[async_trait::async_trait]
pub trait Authorizer: Send + Sync {
    /// Is the principal a MEMBER of the workspace?
    async fn is_member(&self, principal: Uuid, workspace: Uuid) -> Result<bool, AuthzError>;
    /// May the principal, calling from `workspace`, SELECT the lake table?
    async fn can_select(
        &self,
        principal: Uuid,
        workspace: Uuid,
        table_id: Uuid,
    ) -> Result<bool, AuthzError>;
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
    /// Runs a checked SELECT and returns at most `max_rows` rows.
    async fn run(
        &self,
        workspace: &WorkspaceDatabase,
        sql: &str,
        max_rows: u32,
    ) -> Result<QueryResult, EngineError>;
}
