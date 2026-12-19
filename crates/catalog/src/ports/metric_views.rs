//! Metric view definitions (domain::metric_view): one row per metric view
//! table entry, keyed by its table id, removed with it.

use async_trait::async_trait;
use lake_kernel::application::AppResult;
use uuid::Uuid;

use crate::domain::metric_view::MetricViewSpec;

/// A saved definition: the YAML as written, the parsed spec and the tables
/// it reads (`catalog.schema.table`, sorted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredDefinition {
    pub table_id: Uuid,
    pub yaml: String,
    pub spec: MetricViewSpec,
    pub sources: Vec<String>,
}

#[async_trait]
pub trait MetricViewRepository: Send {
    /// The definition of a metric view's table entry, if any.
    async fn definition(&mut self, table: Uuid) -> AppResult<Option<StoredDefinition>>;
    /// Insert or replace the definition.
    async fn put_definition(&mut self, d: &StoredDefinition) -> AppResult<()>;
    /// Remove the definition (before its table entry goes).
    async fn delete_definition(&mut self, table: Uuid) -> AppResult<()>;
    /// Set the metric view's table entry comment (None clears it) and
    /// updated_by / updated_at.
    async fn touch_entry(
        &mut self,
        table: Uuid,
        comment: Option<&str>,
        updated_by: &str,
    ) -> AppResult<()>;
}
