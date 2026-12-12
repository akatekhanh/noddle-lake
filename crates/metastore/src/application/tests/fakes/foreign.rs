//! Foreign catalogs' listing state over the fakes: no listing is ever
//! pending or claimed (no data plane runs in service tests).

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::MemUow;
use crate::ports::{ForeignSyncQueue, ForeignSyncWork};
use lake_catalog::domain::foreign::{ForeignSource, SyncState};
use lake_catalog::ports::{ForeignRepository, SyncRequest};
use lake_kernel::application::AppResult;

#[async_trait]
impl ForeignRepository for MemUow {
    async fn foreign_catalog_name(&mut self, catalog: Uuid) -> AppResult<Option<String>> {
        Ok(self
            .work
            .catalogs
            .iter()
            .find(|c| c.id == catalog && c.foreign.is_some())
            .map(|c| c.name.clone()))
    }
    async fn sync_state(&mut self, _catalog: Uuid) -> AppResult<Option<SyncState>> {
        Ok(None)
    }
    async fn request_sync(&mut self, _request: &SyncRequest) -> AppResult<()> {
        Ok(())
    }
    async fn finish_sync(
        &mut self,
        _catalog: Uuid,
        _at: DateTime<Utc>,
        _error: Option<&str>,
    ) -> AppResult<()> {
        Ok(())
    }
    async fn set_table_metadata(
        &mut self,
        table: Uuid,
        metadata: &Value,
        _at: DateTime<Utc>,
    ) -> AppResult<()> {
        if let Some(t) = self.work.tables.iter_mut().find(|t| t.id == table) {
            t.metadata = Some(metadata.clone());
        }
        Ok(())
    }
    async fn delete_schema(&mut self, schema: Uuid) -> AppResult<()> {
        self.work.schemas.retain(|s| s.id != schema);
        Ok(())
    }
    async fn catalogs_using(&mut self, connection: Uuid) -> AppResult<Vec<String>> {
        let mut names: Vec<String> = self
            .work
            .catalogs
            .iter()
            .filter(|c| {
                c.foreign
                    .as_ref()
                    .and_then(ForeignSource::connection_id)
                    .is_some_and(|id| id == connection)
            })
            .map(|c| c.name.clone())
            .collect();
        names.sort();
        Ok(names)
    }
    async fn catalog_of_instance(&mut self, instance: Uuid) -> AppResult<Option<String>> {
        Ok(self
            .work
            .catalogs
            .iter()
            .find(|c| {
                c.foreign
                    .as_ref()
                    .and_then(ForeignSource::instance_id)
                    .is_some_and(|id| id == instance)
            })
            .map(|c| c.name.clone()))
    }
    async fn delete_catalog(&mut self, catalog: Uuid) -> AppResult<()> {
        self.work.catalogs.retain(|c| c.id != catalog);
        self.work.bindings.retain(|(c, _)| *c != catalog);
        Ok(())
    }
}

/// No listing is ever pending.
pub struct MemForeignQueue;

#[async_trait]
impl ForeignSyncQueue for MemForeignQueue {
    async fn claim(
        &self,
        _account: Option<Uuid>,
        _limit: usize,
        _lease: Duration,
    ) -> AppResult<Vec<ForeignSyncWork>> {
        Ok(vec![])
    }
}
