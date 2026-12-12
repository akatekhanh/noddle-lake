//! The OltpProvider interface (ADR-014): everything a data-plane job needs
//! from operational Postgres. Implementations speak the Postgres wire
//! protocol only; provider-specific APIs stay inside them.

use std::path::{Path, PathBuf};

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

/// One source row read for a backfill: every column as Postgres prints it
/// as text, in table order; `None` is SQL NULL.
pub type SourceRow = Vec<Option<String>>;

/// Databases behind database instances, on whatever runs Postgres.
#[async_trait]
pub trait OltpProvider: Send + Sync {
    /// Create the database when it does not exist yet.
    async fn provision(&self, database: &str) -> Result<(), OltpError>;
    /// Whether the database exists (a cleanup of a dropped instance has
    /// nothing left to drop).
    async fn exists(&self, database: &str) -> Result<bool, OltpError>;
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
    /// Take the feed's run lock for the life of this session, so two runs
    /// (or a run and the cleanup) of one feed never overlap. Unavailable
    /// when another session holds it.
    async fn lock_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError>;
    /// Open a REPEATABLE READ snapshot over the source table and a cursor on
    /// it; returns the source's column names in table order. Call after the
    /// slot exists, so every transaction the slot will not decode is visible.
    async fn open_snapshot(&mut self, table: &PgTable) -> Result<Vec<String>, OltpError>;
    /// The next at most `max_rows` rows of the snapshot; fewer means the end.
    async fn fetch_snapshot(&mut self, max_rows: u32) -> Result<Vec<SourceRow>, OltpError>;
    /// End the snapshot transaction.
    async fn close_snapshot(&mut self) -> Result<(), OltpError>;
    /// Drop the slot and the publication of a deleted feed, if they exist.
    async fn drop_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError>;
    /// Drop the Postgres table of a deleted synced table, if it exists.
    async fn drop_table(&mut self, table: &PgTable) -> Result<(), OltpError>;
}

/// A short-lived login on one database (generateDatabaseCredential).
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub database: String,
    /// Plain Postgres name starting with `role_prefix`.
    pub role: String,
    /// Shown to the caller once; never logged.
    pub password: String,
    /// Unix seconds; Postgres refuses the password after it.
    pub valid_until: i64,
    /// Read and write (CAN_MANAGE and up) or read only (CAN_USE).
    pub write: bool,
    /// Connections the database accepts in total (its capacity).
    pub database_connection_limit: i32,
    /// Every login of this database starts with it; expired ones are dropped.
    pub role_prefix: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("database", &self.database)
            .field("role", &self.role)
            .field("valid_until", &self.valid_until)
            .field("write", &self.write)
            .finish_non_exhaustive()
    }
}

/// Daily operations on a database instance's database.
#[async_trait]
pub trait DatabaseAdmin: Send + Sync {
    /// Host and port apps connect to.
    fn endpoint(&self) -> (String, u16);
    /// Stop (`allow` false: revoke CONNECT, refuse new connections and end
    /// the open ones; returns how many ended) or start the database again.
    async fn set_connections(&self, database: &str, allow: bool) -> Result<u64, OltpError>;
    /// Drop the database's expired logins, then create `login` with grants
    /// on every schema, table and sequence of the database.
    async fn issue_login(&self, login: &Login) -> Result<(), OltpError>;
    /// A logical dump of the database as SQL (psql restores it) written to
    /// `out`; returns the bytes written.
    async fn dump(&self, database: &str, out: &Path) -> Result<u64, OltpError>;
}
