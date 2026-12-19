//! In-memory EvaluationRepository (migration 0046), scoped to the unit of
//! work's workspace like the RLS policy.

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use crate::domain::ai::evaluation::{EvaluationDataset, EvaluationRun};
use crate::ports::EvaluationRepository;
use lake_kernel::application::AppResult;

/// Evaluation datasets and runs.
#[derive(Clone, Default)]
pub struct Evaluations {
    pub datasets: Vec<EvaluationDataset>,
    pub runs: Vec<EvaluationRun>,
}

#[async_trait]
impl EvaluationRepository for MemUow {
    async fn insert_dataset(&mut self, d: &EvaluationDataset) -> AppResult<()> {
        self.work.evaluations.datasets.push(d.clone());
        Ok(())
    }

    async fn dataset(&mut self, id: Uuid) -> AppResult<Option<EvaluationDataset>> {
        let ws = self.tenant.workspace_id;
        let all = &self.work.evaluations.datasets;
        Ok(all
            .iter()
            .find(|d| d.id == id && d.workspace_id == ws)
            .cloned())
    }

    async fn dataset_by_table(&mut self, table_id: Uuid) -> AppResult<Option<EvaluationDataset>> {
        let ws = self.tenant.workspace_id;
        let all = &self.work.evaluations.datasets;
        Ok(all
            .iter()
            .find(|d| d.table_id == table_id && d.workspace_id == ws)
            .cloned())
    }

    async fn datasets(&mut self) -> AppResult<Vec<EvaluationDataset>> {
        let ws = self.tenant.workspace_id;
        let mut out: Vec<EvaluationDataset> = self
            .work
            .evaluations
            .datasets
            .iter()
            .filter(|d| d.workspace_id == ws)
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(out)
    }

    async fn delete_dataset(&mut self, id: Uuid) -> AppResult<()> {
        let ws = self.tenant.workspace_id;
        let e = &mut self.work.evaluations;
        e.datasets.retain(|d| !(d.id == id && d.workspace_id == ws));
        e.runs.retain(|r| r.dataset_id != id);
        Ok(())
    }

    async fn insert_run(&mut self, r: &EvaluationRun) -> AppResult<()> {
        self.work.evaluations.runs.push(r.clone());
        Ok(())
    }

    async fn run(&mut self, id: Uuid) -> AppResult<Option<EvaluationRun>> {
        let ws = self.tenant.workspace_id;
        let all = &self.work.evaluations.runs;
        Ok(all
            .iter()
            .find(|r| r.id == id && r.workspace_id == ws)
            .cloned())
    }

    async fn run_of_job(&mut self, job_id: Uuid) -> AppResult<Option<EvaluationRun>> {
        let all = &self.work.evaluations.runs;
        Ok(all.iter().find(|r| r.job_id == job_id).cloned())
    }

    async fn runs(&mut self, dataset: Option<Uuid>) -> AppResult<Vec<EvaluationRun>> {
        let ws = self.tenant.workspace_id;
        let mut out: Vec<EvaluationRun> = self
            .work
            .evaluations
            .runs
            .iter()
            .filter(|r| r.workspace_id == ws && dataset.is_none_or(|d| r.dataset_id == d))
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(out)
    }
}
