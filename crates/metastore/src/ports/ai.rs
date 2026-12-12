//! Ports of the AI context (business-spec ai): serving endpoints, their
//! usage, vector search endpoints and indexes and feature tables of the
//! calling workspace, inside the unit of work. Connections and registered
//! models are catalog objects (lake_catalog ObjectRepository).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::ai::{
    FeatureTable, ServingEndpoint, ServingLevel, UsageEvent, VectorEndpoint, VectorIndex,
    VectorLevel,
};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

/// One ACL row of an AI workspace object: principal, level, stored subject.
pub type AclRow<L> = (String, L, String);

/// The AI objects of the calling workspace (part of the unit of work).
#[async_trait]
pub trait AiRepository: Send {
    /// Fails with AlreadyExists on a duplicate name in the workspace.
    async fn insert_endpoint(&mut self, e: &ServingEndpoint) -> AppResult<()>;
    async fn endpoint_by_name(&mut self, name: &str) -> AppResult<Option<ServingEndpoint>>;
    /// Every endpoint of the workspace, by name.
    async fn endpoints(&mut self) -> AppResult<Vec<ServingEndpoint>>;
    /// Persist state and configuration.
    async fn update_endpoint(&mut self, e: &ServingEndpoint) -> AppResult<()>;
    async fn delete_endpoint(&mut self, id: Uuid) -> AppResult<bool>;
    /// The endpoint with id `id` (the permissions API addresses it by id).
    async fn endpoint_by_id(&mut self, id: Uuid) -> AppResult<Option<ServingEndpoint>>;
    /// Granted ACL rows (the permissions API writes them).
    async fn endpoint_acl(&mut self, id: Uuid) -> AppResult<Vec<AclRow<ServingLevel>>>;
    /// Record a grant; false when it was already there.
    async fn put_endpoint_acl(&mut self, id: Uuid, row: AclRow<ServingLevel>) -> AppResult<bool>;
    /// Remove a grant; false when there was none.
    async fn remove_endpoint_acl(
        &mut self,
        id: Uuid,
        principal: &str,
        level: ServingLevel,
    ) -> AppResult<bool>;

    /// Record one usage event; a replayed request id is ignored.
    async fn record_usage(&mut self, e: &UsageEvent) -> AppResult<()>;
    /// Usage events of an endpoint in [start, end), oldest first.
    async fn usage(
        &mut self,
        endpoint: Uuid,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> AppResult<Vec<UsageEvent>>;

    /// Fails with AlreadyExists on a duplicate name in the workspace.
    async fn insert_vector_endpoint(&mut self, e: &VectorEndpoint) -> AppResult<()>;
    async fn vector_endpoint_by_name(&mut self, name: &str) -> AppResult<Option<VectorEndpoint>>;
    /// Every vector endpoint of the workspace with its index count, by name.
    async fn vector_endpoints(&mut self) -> AppResult<Vec<(VectorEndpoint, i64)>>;
    async fn delete_vector_endpoint(&mut self, id: Uuid) -> AppResult<bool>;
    /// The vector endpoint with id `id` (the permissions API addresses it by id).
    async fn vector_endpoint_by_id(&mut self, id: Uuid) -> AppResult<Option<VectorEndpoint>>;
    async fn vector_endpoint_acl(&mut self, id: Uuid) -> AppResult<Vec<AclRow<VectorLevel>>>;
    /// Record a grant; false when it was already there.
    async fn put_vector_acl(&mut self, id: Uuid, row: AclRow<VectorLevel>) -> AppResult<bool>;
    /// Remove a grant; false when there was none.
    async fn remove_vector_acl(
        &mut self,
        id: Uuid,
        principal: &str,
        level: VectorLevel,
    ) -> AppResult<bool>;

    /// Fails with AlreadyExists on a duplicate index name.
    async fn insert_index(&mut self, i: &VectorIndex) -> AppResult<()>;
    async fn index_by_name(&mut self, name: &str) -> AppResult<Option<VectorIndex>>;
    async fn index_by_id(&mut self, id: Uuid) -> AppResult<Option<VectorIndex>>;
    /// Every index of the workspace, by name.
    async fn indexes(&mut self) -> AppResult<Vec<VectorIndex>>;
    /// Indexes hosted by a vector endpoint.
    async fn indexes_of(&mut self, endpoint: Uuid) -> AppResult<Vec<VectorIndex>>;
    /// Persist status, counts and the last sync job.
    async fn update_index(&mut self, i: &VectorIndex) -> AppResult<()>;
    async fn delete_index(&mut self, id: Uuid) -> AppResult<()>;

    /// Mark a catalog table as a feature table.
    async fn insert_feature_table(&mut self, f: &FeatureTable) -> AppResult<()>;
    /// Feature tables of the account's metastore after `after` (full name), by full name.
    async fn feature_tables(
        &mut self,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<FeatureTable>>;
}

/// Every tenant's vector indexes, as the scheduler sees them (role
/// lake_scheduler): only ids and tenants; every change is made in the
/// tenant's own unit of work.
#[async_trait]
pub trait AiFleet: Send + Sync {
    /// Continuous indexes to look at (at most `limit`), least recently
    /// synced first.
    async fn continuous_indexes(&self, limit: usize) -> AppResult<Vec<(Tenant, Uuid)>>;
}
