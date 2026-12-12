//! What a workspace purge needs (ADR-039): the plane's object storage, to
//! list and delete everything under a managed prefix, and the serving
//! engine, to drop the workspace's database and reader.

use super::{ServingError, StorageError};
use crate::domain::serving::WorkspaceDatabase;

/// One page of objects under a prefix.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyPage {
    /// Full locations, `s3://<bucket>/<key>`.
    pub locations: Vec<String>,
    /// Where the next page starts; None on the last page.
    pub next: Option<String>,
}

/// Objects under a prefix of the plane's own bucket.
#[async_trait::async_trait]
pub trait PrefixStore: Send + Sync {
    /// One page of the objects under `prefix` (`s3://<bucket>/<key>/`),
    /// starting at `token` (None: the first page).
    async fn list_page(&self, prefix: &str, token: Option<&str>) -> Result<KeyPage, StorageError>;
    /// Delete the objects at `locations`; a missing one counts as deleted.
    async fn delete_all(&self, locations: &[String]) -> Result<(), StorageError>;
}

/// The serving engine's side of a workspace purge.
#[async_trait::async_trait]
pub trait ServingPurge: Send + Sync {
    /// Drop the workspace's database, its reader user and its staging
    /// tables, each only if it exists; returns the staging tables dropped.
    async fn drop_workspace(&self, workspace: &WorkspaceDatabase) -> Result<usize, ServingError>;
}
