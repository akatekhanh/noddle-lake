//! The `vector_sync` job (business-spec ai.vector_search): at claim time its
//! spec is rebuilt from the index record in the job's workspace - source
//! and index tables, key and text columns, embedding endpoint - never from
//! the stored payload, which only names the index and pins the snapshot.
//!
//! The spec travels as agent.proto JobSpec.vector_sync, table names inside
//! their catalogs (`schema.table`). When the index embeds text, the spec
//! carries a data token for the job's run-as principal, so the agent's
//! embedding calls through the AI gateway are checked (CAN_QUERY) as that
//! principal; the token lives no longer than the job token.

use chrono::Duration;
use serde_json::Value;
use uuid::Uuid;

use crate::application::Core;
use crate::application::oltp::claims::{InternalSpec, Rebuilt};
use crate::domain::ai::EmbeddingSource;
use crate::domain::token::DataTokenClaims;
use crate::domain::{Job, JobKind};
use crate::ports::{Completion, UnitOfWork};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::principal::principal_id;

/// The agent's work for one sync (agent.proto VectorSyncSpec). `data_token`
/// is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct VectorSyncSpec {
    pub index_id: Uuid,
    /// The source table's catalog and `schema.table` inside it.
    pub source_catalog: String,
    pub source_table: String,
    pub snapshot_id: i64,
    pub primary_key: String,
    pub source_column: String,
    /// The index table's catalog and `schema.table` inside it.
    pub index_catalog: String,
    pub index_table: String,
    /// Serving endpoint that embeds the text column, or None when the
    /// source column already holds vectors of `embedding_dimension`.
    pub embedding_endpoint: Option<String>,
    pub embedding_dimension: Option<u32>,
    pub data_token: Option<String>,
}

impl std::fmt::Debug for VectorSyncSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VectorSyncSpec")
            .field("index_id", &self.index_id)
            .field("source_table", &self.source_table)
            .field("snapshot_id", &self.snapshot_id)
            .field("index_table", &self.index_table)
            .finish_non_exhaustive()
    }
}

/// (`catalog`, `schema.table`) of a full name.
fn split_name(full_name: &str) -> (String, String) {
    let (catalog, rest) = full_name.split_once('.').unwrap_or_default();
    (catalog.to_string(), rest.to_string())
}

fn index_id(job: &Job) -> Option<Uuid> {
    Uuid::parse_str(job.payload.get("index_id")?.as_str()?).ok()
}

/// A data token for the job's run-as principal (for the AI gateway).
async fn data_token(core: &Core, job: &Job, account: Uuid) -> AppResult<String> {
    let store = super::super::tenancy::load(core, account)
        .await?
        .fga_store
        .ok_or_else(|| AppError::internal("the account has no authorization store"))?;
    let ttl = Duration::seconds(core.deps.settings.job_token_ttl_secs.max(60));
    let exp = (core.now() + ttl).timestamp();
    let claims = DataTokenClaims::new(principal_id(&job.run_as), job.workspace_id, exp)
        .in_account(account, &store);
    core.deps.tokens.sign_data(&claims)
}

/// The spec of a vector_sync job, or why it can never run: the index or a
/// table is gone, or the source gained a row filter or column mask.
pub async fn rebuild(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    job: &Job,
    account: Uuid,
) -> AppResult<Rebuilt> {
    let refused = |why: &str| Ok(Rebuilt::Refused(why.to_string()));
    let Some(id) = index_id(job) else {
        return refused("the job names no vector index");
    };
    let Some(index) = uow.ai().index_by_id(id).await? else {
        return refused("the vector index was deleted");
    };
    let (Some(source), Some(table)) = (
        uow.tables().table_by_id(index.source_table_id).await?,
        uow.tables().table_by_id(index.table_id).await?,
    ) else {
        return refused("the index's source or index table was dropped");
    };
    if !uow.policies().table_policies(source.id).await?.is_empty() {
        return refused(super::vector::POLICY_SOURCE);
    }
    let latest = super::vector::snapshot_of(&source).unwrap_or(-1);
    let snapshot_id = job
        .payload
        .get("snapshot_id")
        .and_then(Value::as_i64)
        .unwrap_or(latest);
    uow.principals()
        .record(principal_id(&job.run_as), &job.run_as)
        .await?;
    let (endpoint, dimension, token) = match &index.embedding {
        EmbeddingSource::Endpoint(name) => (
            Some(name.clone()),
            None,
            Some(data_token(core, job, account).await?),
        ),
        EmbeddingSource::Vectors(d) => (None, Some(*d), None),
    };
    let (source_catalog, source_table) = split_name(&source.full_name());
    let (index_catalog, index_table) = split_name(&table.full_name());
    let spec = VectorSyncSpec {
        index_id: index.id,
        source_catalog,
        source_table,
        snapshot_id,
        primary_key: index.primary_key.clone(),
        source_column: index.source_column.clone(),
        index_catalog: index_catalog.clone(),
        index_table,
        embedding_endpoint: endpoint,
        embedding_dimension: dimension,
        data_token: token,
    };
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        catalog: index_catalog,
        vector_sync: Some(spec),
        ..InternalSpec::default()
    })))
}

/// A succeeded sync: the index holds the pinned snapshot and the row count
/// the agent reported.
pub fn completion(job: &Job) -> Option<Completion> {
    if job.kind != JobKind::VectorSync {
        return None;
    }
    Some(Completion::VectorSynced {
        index_id: index_id(job)?,
        snapshot_id: job.payload.get("snapshot_id")?.as_i64()?,
        indexed_rows: job.result.as_ref()?.get("indexed_rows")?.as_i64()?,
    })
}
