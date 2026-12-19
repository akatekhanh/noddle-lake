//! Q&A spaces of the calling workspace and their ACL rows (migration 0043,
//! phase 16), part of the unit of work.

use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::qa_spaces::{QaSpace, QaSpaceKey, QaSpaceLevel};
use lake_kernel::application::AppResult;
use lake_kernel::ports::StoredSubject;

#[async_trait]
pub trait QaSpaceRepository: Send {
    async fn insert(&mut self, s: &QaSpace) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<QaSpace>>;
    /// Spaces by (title, id), strictly after `after`.
    async fn list(&mut self, after: Option<&QaSpaceKey>, limit: usize) -> AppResult<Vec<QaSpace>>;
    /// Writes the definition and the update stamp.
    async fn update(&mut self, s: &QaSpace) -> AppResult<()>;
    /// Deletes the space with its ACL rows.
    async fn delete(&mut self, id: Uuid) -> AppResult<()>;
    /// (principal, level) rows; the owner is never a row.
    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, QaSpaceLevel)>>;
    /// Returns true when the row is new; `subject` is its tuple's subject.
    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: QaSpaceLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn acl_remove(
        &mut self,
        id: Uuid,
        principal: &str,
        level: QaSpaceLevel,
    ) -> AppResult<Option<StoredSubject>>;
}
