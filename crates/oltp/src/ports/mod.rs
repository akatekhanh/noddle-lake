//! The OltpProvider interface (ADR-014): everything a data-plane job needs
//! from operational Postgres. Implementations speak the Postgres wire
//! protocol only; provider-specific APIs stay inside them.

use std::path::PathBuf;

use async_trait::async_trait;

use crate::domain::{Lsn, PgColumn, PgTable};

/// Why an OLTP step failed. Messages never quote row values: they name the
/// step and the SQLSTATE only (P-BOUNDARY-01, agent.proto FailJob).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OltpError {
    /// Worth retrying: unreachable server, missing database (still being
    /// provisioned), lock or resource trouble.
    #[error("operational Postgres unavailable: {0}")]
    Unavailable(String),
    /// Cannot succeed as asked (no primary key, bad data, missing table).
    #[error("operational Postgres refused: {0}")]
    Refused(String),
}

/// One snapshot of a synced table, ready to replace the Postgres table.
#[derive(Clone, Debug)]
pub struct TableLoad {
    pub target: PgTable,
    pub columns: Vec<PgColumn>,
    /// CSV without a header, NULL written as `\N` (lake-worker export).
    pub csv_path: PathBuf,
    /// Table COMMENT: where the rows came from.
    pub comment: String,
    /// Makes the staging table name unique to one job.
    pub staging_suffix: String,
}

/// The Postgres side of one change feed. The publication has the slot's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedSource {
    pub table: PgTable,
    pub slot: String,
}

/// Databases behind database instances, on whatever runs Postgres.
#[async_trait]
pub trait OltpProvider: Send + Sync {
    /// Create the database when it does not exist yet.
    async fn provision(&self, database: &str) -> Result<(), OltpError>;
    /// Drop the database and the replication slots that use it, if any.
    async fn drop_database(&self, database: &str) -> Result<(), OltpError>;
    /// A session inside one database.
    async fn connect(&self, database: &str) -> Result<Box<dyn OltpSession>, OltpError>;
}

/// What jobs do inside one database.
#[async_trait]
pub trait OltpSession: Send {
    /// Load the CSV into a staging table and swap it in as the target in one
    /// transaction; returns the rows loaded.
    async fn replace_table(&mut self, load: &TableLoad) -> Result<u64, OltpError>;
    /// Check the source has a primary key, then create its publication and
    /// logical replication slot (pgoutput) when missing.
    async fn ensure_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError>;
    /// Raw pgoutput messages of whole transactions after the slot's position,
    /// without consuming them; stops after about `max_changes` messages.
    async fn peek_changes(
        &mut self,
        feed: &FeedSource,
        max_changes: u32,
    ) -> Result<Vec<Vec<u8>>, OltpError>;
    /// Confirm everything up to `upto`: later peeks start after it.
    async fn advance_slot(&mut self, feed: &FeedSource, upto: Lsn) -> Result<(), OltpError>;
}
