//! Catalog search's store (searchObjects, phase 14): candidates by name,
//! comment and column names within the unit of work's tenant, before any
//! visibility check (the application trims them).

use async_trait::async_trait;
use lake_kernel::application::AppResult;

use crate::domain::search::{Candidate, SearchKind, Terms};

#[async_trait]
pub trait SearchRepository: Send {
    /// At most `limit` objects of `kind` that match every term
    /// (domain::search::matches), best name matches first. Staged tables
    /// and the tables behind vector indexes are not tables here.
    async fn candidates(
        &mut self,
        kind: SearchKind,
        terms: &Terms,
        limit: usize,
    ) -> AppResult<Vec<Candidate>>;
}
