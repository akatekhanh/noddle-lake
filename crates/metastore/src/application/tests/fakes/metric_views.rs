//! In-memory MetricViewRepository (migration 0041).

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use lake_catalog::ports::{MetricViewRepository, StoredDefinition};
use lake_kernel::application::{AppError, AppResult};

#[async_trait]
impl MetricViewRepository for MemUow {
    async fn definition(&mut self, table: Uuid) -> AppResult<Option<StoredDefinition>> {
        Ok(self
            .work
            .metric_views
            .iter()
            .find(|d| d.table_id == table)
            .cloned())
    }

    async fn put_definition(&mut self, d: &StoredDefinition) -> AppResult<()> {
        self.work.metric_views.retain(|x| x.table_id != d.table_id);
        self.work.metric_views.push(d.clone());
        Ok(())
    }

    async fn delete_definition(&mut self, table: Uuid) -> AppResult<()> {
        self.work.metric_views.retain(|x| x.table_id != table);
        Ok(())
    }

    async fn touch_entry(
        &mut self,
        table: Uuid,
        comment: Option<&str>,
        updated_by: &str,
    ) -> AppResult<()> {
        let t = self
            .work
            .tables
            .iter_mut()
            .find(|t| t.id == table)
            .ok_or_else(|| AppError::internal("metric view entry vanished"))?;
        t.comment = comment.map(str::to_string);
        t.audit.updated_by = Some(updated_by.to_string());
        t.audit.updated_at = Some(chrono::Utc::now());
        Ok(())
    }
}
