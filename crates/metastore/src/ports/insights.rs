//! Repository port of query history (business-spec insights.query_history,
//! migration 0012): the M1 entries of the calling workspace. Part of the
//! unit of work.

use async_trait::async_trait;

use crate::domain::insights::{HistoryFilter, HistoryKey, QueryHistoryEntry};
use lake_kernel::application::AppResult;

#[async_trait]
pub trait QueryHistoryRepository: Send {
    /// Insert or replace each entry by statement id (a later report of the
    /// same statement wins).
    async fn upsert(&mut self, entries: &[QueryHistoryEntry]) -> AppResult<()>;
    /// Entries matching `filter`, newest first (started_at, statement_id
    /// descending), strictly after `after`, at most `limit`.
    async fn list(
        &mut self,
        filter: &HistoryFilter,
        after: Option<HistoryKey>,
        limit: usize,
    ) -> AppResult<Vec<QueryHistoryEntry>>;
}
