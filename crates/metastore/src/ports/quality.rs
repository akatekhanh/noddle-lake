//! Quality monitors and their refreshes (migration 0044): the tenant's
//! rows through the unit of work, and the scheduler's cross-tenant view.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;
use uuid::Uuid;

use crate::domain::quality::{MonitorRefresh, StoredMonitor};

#[async_trait]
pub trait QualityMonitorRepository: Send {
    /// The monitor of a table, if any.
    async fn monitor(&mut self, table: Uuid) -> AppResult<Option<StoredMonitor>>;
    /// Like `monitor`, locking the row for this transaction (refresh starts
    /// and schedule slots are serialized on it).
    async fn lock_monitor(&mut self, table: Uuid) -> AppResult<Option<StoredMonitor>>;
    /// ALREADY_EXISTS when the table has one.
    async fn insert_monitor(&mut self, m: &StoredMonitor) -> AppResult<()>;
    /// Definition, metric tables, next slot and updated_*.
    async fn update_monitor(&mut self, m: &StoredMonitor) -> AppResult<()>;
    /// The monitor and its refreshes.
    async fn delete_monitor(&mut self, table: Uuid) -> AppResult<()>;
    /// The table's refreshes, newest first.
    async fn refreshes(&mut self, table: Uuid, limit: usize) -> AppResult<Vec<MonitorRefresh>>;
    async fn refresh(&mut self, id: Uuid) -> AppResult<Option<MonitorRefresh>>;
    async fn insert_refresh(&mut self, r: &MonitorRefresh) -> AppResult<()>;
    /// State, error and finished_at.
    async fn save_refresh(&mut self, r: &MonitorRefresh) -> AppResult<()>;
}

/// One monitor (and refresh) the scheduler looks at, in its tenant: the
/// monitor's account and the workspace its refreshes run in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorItem {
    pub tenant: Tenant,
    pub table_id: Uuid,
    pub refresh_id: Option<Uuid>,
}

/// The scheduler's cross-tenant view (role lake_scheduler): ids and
/// tenants only; every change is made in the tenant's own unit of work.
#[async_trait]
pub trait QualitySchedule: Send + Sync {
    /// Monitors whose next slot has come.
    async fn due(&self, now: DateTime<Utc>, limit: usize) -> AppResult<Vec<MonitorItem>>;
    /// Pending and running refreshes, oldest first.
    async fn active_refreshes(&self, limit: usize) -> AppResult<Vec<MonitorItem>>;
}
