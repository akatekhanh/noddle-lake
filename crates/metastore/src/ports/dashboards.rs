//! Dashboards of the calling workspace and their ACL rows (migration 0040),
//! part of the unit of work.

use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::dashboards::{Dashboard, DashboardKey, DashboardLevel};
use lake_kernel::application::AppResult;
use lake_kernel::ports::StoredSubject;

#[async_trait]
pub trait DashboardRepository: Send {
    async fn insert(&mut self, d: &Dashboard) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Dashboard>>;
    /// Dashboards by (draft title, id), strictly after `after`.
    async fn list(
        &mut self,
        after: Option<&DashboardKey>,
        limit: usize,
    ) -> AppResult<Vec<Dashboard>>;
    /// Writes the draft, the published version and the update stamp.
    async fn update(&mut self, d: &Dashboard) -> AppResult<()>;
    /// Deletes the dashboard with its ACL rows.
    async fn delete(&mut self, id: Uuid) -> AppResult<()>;
    /// (principal, level) rows; the owner is never a row.
    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, DashboardLevel)>>;
    /// Returns true when the row is new; `subject` is its tuple's subject.
    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: DashboardLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn acl_remove(
        &mut self,
        id: Uuid,
        principal: &str,
        level: DashboardLevel,
    ) -> AppResult<Option<StoredSubject>>;
}
