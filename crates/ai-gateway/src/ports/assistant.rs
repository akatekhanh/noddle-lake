//! What the SQL assistant (phase 15) needs besides the invoke service: the
//! workspace's chat default and a catalog token for the caller from the
//! control plane, and the catalog's metadata reads (getTable, listTables,
//! getMetricView) made with that token, so the catalog's own browse rules
//! decide what the assistant may see. Metadata comes back as the catalog's
//! JSON; `domain::assistant::grounding` keeps only names, types and
//! comments of it (never row values, properties or locations).

use serde_json::Value;

use crate::domain::AiError;

/// The control plane's side of the assistant; every call acts for the
/// caller's data token.
#[async_trait::async_trait]
pub trait AssistantControl: Send + Sync {
    /// The workspace's chat default endpoint (getAiFunctionSettings,
    /// endpoint names only, M1); None when unset.
    async fn chat_default(&self, data_token: &str) -> Result<Option<String>, AiError>;
    /// A short-lived catalog token for the data token's principal and
    /// workspace (secret); None when this control plane mints none.
    async fn catalog_token(&self, data_token: &str) -> Result<Option<String>, AiError>;
}

/// The catalog's metadata reads, as the catalog token's principal. A
/// securable the caller may not browse answers None (or nothing), exactly
/// as the catalog answers it NOT_FOUND or PERMISSION_DENIED.
#[async_trait::async_trait]
pub trait CatalogReader: Send + Sync {
    /// getTable `catalog.schema.table`.
    async fn table(&self, catalog_token: &str, full_name: &str) -> Result<Option<Value>, AiError>;
    /// listTables of one schema, first page of at most `max`.
    async fn tables(
        &self,
        catalog_token: &str,
        catalog: &str,
        schema: &str,
        max: u32,
    ) -> Result<Vec<Value>, AiError>;
    /// getMetricView `catalog.schema.view`; None as well when the catalog
    /// has no metric view API.
    async fn metric_view(
        &self,
        catalog_token: &str,
        full_name: &str,
    ) -> Result<Option<Value>, AiError>;
}
