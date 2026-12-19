//! Evaluation datasets and runs of the calling workspace (migration 0046,
//! phase 17), part of the unit of work. Definitions only (M1).

use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::ai::evaluation::{EvaluationDataset, EvaluationRun};
use lake_kernel::application::AppResult;

#[async_trait]
pub trait EvaluationRepository: Send {
    async fn insert_dataset(&mut self, d: &EvaluationDataset) -> AppResult<()>;
    async fn dataset(&mut self, id: Uuid) -> AppResult<Option<EvaluationDataset>>;
    async fn dataset_by_table(&mut self, table_id: Uuid) -> AppResult<Option<EvaluationDataset>>;
    /// Every dataset of the workspace, newest first.
    async fn datasets(&mut self) -> AppResult<Vec<EvaluationDataset>>;
    /// Deletes the dataset and its runs' records (the tables stay).
    async fn delete_dataset(&mut self, id: Uuid) -> AppResult<()>;
    async fn insert_run(&mut self, r: &EvaluationRun) -> AppResult<()>;
    async fn run(&mut self, id: Uuid) -> AppResult<Option<EvaluationRun>>;
    /// The run an evaluation job belongs to (the scheduler's claim).
    async fn run_of_job(&mut self, job_id: Uuid) -> AppResult<Option<EvaluationRun>>;
    /// Runs of the workspace (of one dataset when given), newest first.
    async fn runs(&mut self, dataset: Option<Uuid>) -> AppResult<Vec<EvaluationRun>>;
}
