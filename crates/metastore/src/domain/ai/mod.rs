//! The AI platform product (business-spec ai, ADR-026): serving endpoints
//! and their configuration, vector search endpoints and indexes, feature
//! tables, and the usage the AI gateway reports. Prompts, completions and
//! embeddings never reach this crate (M2, data plane only).

pub mod config;
pub mod evaluation;
pub mod feature_serving;
pub mod gateway;
pub mod index;
pub mod levels;
pub mod usage;

use chrono::{DateTime, Utc};
use uuid::Uuid;

pub use config::{ServingConfig, Task};
pub use gateway::{InferenceKind, InferenceTableNames, InferenceTables};
pub use index::{EmbeddingSource, IndexStatus, SyncMode};
pub use levels::{ServingLevel, VectorLevel};
pub use usage::{UsageBucket, UsageEvent};

/// The answer when an endpoint would host a model (ADR-026: no hosted models).
pub const NO_HOSTING: &str = "FAILED_PRECONDITION: hosting models is not available; serve an external model through an OPENAI_COMPATIBLE connection.";

/// openapi ServingEndpoint.state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointState {
    NotReady,
    Ready,
    UpdateFailed,
    Stopped,
}

impl EndpointState {
    pub fn as_str(self) -> &'static str {
        match self {
            EndpointState::NotReady => "NOT_READY",
            EndpointState::Ready => "READY",
            EndpointState::UpdateFailed => "UPDATE_FAILED",
            EndpointState::Stopped => "STOPPED",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "READY" => EndpointState::Ready,
            "UPDATE_FAILED" => EndpointState::UpdateFailed,
            "STOPPED" => EndpointState::Stopped,
            _ => EndpointState::NotReady,
        }
    }
}

/// One serving endpoint of a workspace. External models need no
/// provisioning, so an endpoint is READY once recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct ServingEndpoint {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub state: EndpointState,
    pub config: ServingConfig,
    /// Recorded at creation, immutable: whose EXECUTE and USE CONNECTION count.
    pub creator: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The inference tables it created (phase 13).
    pub tables: InferenceTables,
}

/// An endpoint with the caller's highest level on it.
#[derive(Clone, Debug, PartialEq)]
pub struct EndpointView {
    pub endpoint: ServingEndpoint,
    pub caller_level: Option<ServingLevel>,
    /// Names of its inference tables, when it has any (phase 13).
    pub tables: InferenceTableNames,
}

/// One vector search endpoint of a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VectorEndpoint {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub creator: String,
    pub created_at: DateTime<Utc>,
}

/// A vector endpoint with its index count and the caller's level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VectorEndpointView {
    pub endpoint: VectorEndpoint,
    pub index_count: i64,
    pub caller_level: Option<VectorLevel>,
}

/// One vector index: a catalog table (`table_id`) built from a source table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VectorIndex {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub endpoint_id: Uuid,
    pub endpoint_name: String,
    /// `catalog.schema.index`, the index table's full name.
    pub name: String,
    pub table_id: Uuid,
    pub source_table: String,
    pub source_table_id: Uuid,
    pub primary_key: String,
    pub source_column: String,
    pub embedding: EmbeddingSource,
    pub sync: SyncMode,
    pub creator: String,
    pub status: IndexStatus,
    pub indexed_rows: i64,
    pub last_synced_snapshot: Option<i64>,
    pub last_job_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

impl VectorIndex {
    /// The embedded text column of the index table, when the index embeds text.
    pub fn text_column(&self) -> Option<&str> {
        match self.embedding {
            EmbeddingSource::Endpoint(_) => Some(&self.source_column),
            EmbeddingSource::Vectors(_) => None,
        }
    }
}

/// A catalog table marked as a feature table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureTable {
    pub table_id: Uuid,
    pub full_name: String,
    pub primary_keys: Vec<String>,
    pub timestamp_key: Option<String>,
    pub owner: String,
    pub comment: Option<String>,
}
