//! EvaluationRepository: evaluation_datasets and evaluation_runs (migration
//! 0046; RLS scopes every statement to the tenant's workspace, and lets the
//! scheduler read runs at claim).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::ai::evaluation::{EvaluationDataset, EvaluationRun};
use crate::ports::EvaluationRepository;
use lake_kernel::application::{AppError, AppResult};

const DATASET_COLS: &str = "id, workspace_id, table_id, columns, created_at, created_by";
const RUN_COLS: &str = "id, workspace_id, dataset_id, dataset_table_id, candidate_endpoint, \
     candidate_entity, judge_endpoint, scorers, label, max_rows, results_table, job_id, \
     created_at, created_by";

#[derive(sqlx::FromRow)]
struct DatasetRow {
    id: Uuid,
    workspace_id: Uuid,
    table_id: Uuid,
    columns: Vec<String>,
    created_at: DateTime<Utc>,
    created_by: String,
}

impl From<DatasetRow> for EvaluationDataset {
    fn from(r: DatasetRow) -> Self {
        EvaluationDataset {
            id: r.id,
            workspace_id: r.workspace_id,
            table_id: r.table_id,
            columns: r.columns,
            created_at: r.created_at,
            created_by: r.created_by,
        }
    }
}

#[derive(sqlx::FromRow)]
struct RunRow {
    id: Uuid,
    workspace_id: Uuid,
    dataset_id: Uuid,
    dataset_table_id: Uuid,
    candidate_endpoint: String,
    candidate_entity: Option<String>,
    judge_endpoint: Option<String>,
    scorers: Value,
    label: Option<String>,
    max_rows: i32,
    results_table: String,
    job_id: Uuid,
    created_at: DateTime<Utc>,
    created_by: String,
}

impl RunRow {
    fn into_domain(self) -> AppResult<EvaluationRun> {
        Ok(EvaluationRun {
            id: self.id,
            workspace_id: self.workspace_id,
            dataset_id: self.dataset_id,
            dataset_table_id: self.dataset_table_id,
            candidate_endpoint: self.candidate_endpoint,
            candidate_entity: self.candidate_entity,
            judge_endpoint: self.judge_endpoint,
            scorers: serde_json::from_value(self.scorers).map_err(|e| {
                AppError::internal(format!("stored evaluation run row is invalid: {e}"))
            })?,
            label: self.label,
            max_rows: self.max_rows,
            results_table: self.results_table,
            job_id: self.job_id,
            created_at: self.created_at,
            created_by: self.created_by,
        })
    }
}

#[async_trait]
impl EvaluationRepository for PgUnitOfWork {
    async fn insert_dataset(&mut self, d: &EvaluationDataset) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO evaluation_datasets (id, account_id, workspace_id, table_id, columns, \
                 created_at, created_by) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(d.id)
        .bind(self.tenant.account_id)
        .bind(d.workspace_id)
        .bind(d.table_id)
        .bind(&d.columns)
        .bind(d.created_at)
        .bind(&d.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn dataset(&mut self, id: Uuid) -> AppResult<Option<EvaluationDataset>> {
        let sql = format!("SELECT {DATASET_COLS} FROM evaluation_datasets WHERE id = $1");
        let row: Option<DatasetRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn dataset_by_table(&mut self, table_id: Uuid) -> AppResult<Option<EvaluationDataset>> {
        let sql = format!("SELECT {DATASET_COLS} FROM evaluation_datasets WHERE table_id = $1");
        let row: Option<DatasetRow> = sqlx::query_as(&sql)
            .bind(table_id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn datasets(&mut self) -> AppResult<Vec<EvaluationDataset>> {
        let sql = format!(
            "SELECT {DATASET_COLS} FROM evaluation_datasets ORDER BY created_at DESC, id LIMIT 500"
        );
        let rows: Vec<DatasetRow> = sqlx::query_as(&sql)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn delete_dataset(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM evaluation_datasets WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn insert_run(&mut self, r: &EvaluationRun) -> AppResult<()> {
        let scorers = serde_json::to_value(&r.scorers)
            .map_err(|e| AppError::internal(format!("scorers: {e}")))?;
        sqlx::query(
            "INSERT INTO evaluation_runs (id, account_id, workspace_id, dataset_id, \
                 dataset_table_id, candidate_endpoint, candidate_entity, judge_endpoint, scorers, \
                 label, max_rows, results_table, job_id, created_at, created_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)",
        )
        .bind(r.id)
        .bind(self.tenant.account_id)
        .bind(r.workspace_id)
        .bind(r.dataset_id)
        .bind(r.dataset_table_id)
        .bind(&r.candidate_endpoint)
        .bind(&r.candidate_entity)
        .bind(&r.judge_endpoint)
        .bind(scorers)
        .bind(&r.label)
        .bind(r.max_rows)
        .bind(&r.results_table)
        .bind(r.job_id)
        .bind(r.created_at)
        .bind(&r.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn run(&mut self, id: Uuid) -> AppResult<Option<EvaluationRun>> {
        let sql = format!("SELECT {RUN_COLS} FROM evaluation_runs WHERE id = $1");
        let row: Option<RunRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(RunRow::into_domain).transpose()
    }

    async fn run_of_job(&mut self, job_id: Uuid) -> AppResult<Option<EvaluationRun>> {
        let sql = format!("SELECT {RUN_COLS} FROM evaluation_runs WHERE job_id = $1");
        let row: Option<RunRow> = sqlx::query_as(&sql)
            .bind(job_id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(RunRow::into_domain).transpose()
    }

    async fn runs(&mut self, dataset: Option<Uuid>) -> AppResult<Vec<EvaluationRun>> {
        let sql = format!(
            "SELECT {RUN_COLS} FROM evaluation_runs \
             WHERE ($1::uuid IS NULL OR dataset_id = $1) \
             ORDER BY created_at DESC, id LIMIT 500"
        );
        let rows: Vec<RunRow> = sqlx::query_as(&sql)
            .bind(dataset)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(RunRow::into_domain).collect()
    }
}
