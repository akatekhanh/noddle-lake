//! A foreign catalog's listing state (ADR-032): when the data plane last
//! listed the remote database and whether a listing is pending. The
//! listed schemas and tables themselves are ordinary rows of the catalog
//! and table repositories.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use lake_kernel::application::AppResult;
use serde_json::Value;
use uuid::Uuid;

use crate::domain::foreign::SyncState;

/// A listing to ask the data plane for: everything it needs but secrets
/// (the connection's non-secret options, its type and the database).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncRequest {
    pub catalog_id: Uuid,
    /// The workspace the asking caller called from (the listing lands in
    /// its tenant).
    pub workspace_id: Uuid,
    pub connection_id: Uuid,
    /// `POSTGRESQL` or `MYSQL`.
    pub connection_type: String,
    pub options: BTreeMap<String, String>,
    pub database: String,
    pub at: DateTime<Utc>,
}

#[async_trait]
pub trait ForeignRepository: Send {
    /// The name of foreign catalog `catalog`, if it exists.
    async fn foreign_catalog_name(&mut self, catalog: Uuid) -> AppResult<Option<String>>;
    /// The catalog's listing state; None before the first request.
    async fn sync_state(&mut self, catalog: Uuid) -> AppResult<Option<SyncState>>;
    /// Ask for a listing; a pending request keeps its time.
    async fn request_sync(&mut self, request: &SyncRequest) -> AppResult<()>;
    /// A listing landed (`error` when it failed): the request is done.
    async fn finish_sync(
        &mut self,
        catalog: Uuid,
        at: DateTime<Utc>,
        error: Option<&str>,
    ) -> AppResult<()>;
    /// Replace a mirrored table's cached columns.
    async fn set_table_metadata(
        &mut self,
        table: Uuid,
        metadata: &Value,
        at: DateTime<Utc>,
    ) -> AppResult<()>;
    /// Remove a mirrored schema the remote database no longer has (its
    /// tables are removed first).
    async fn delete_schema(&mut self, schema: Uuid) -> AppResult<()>;
}
