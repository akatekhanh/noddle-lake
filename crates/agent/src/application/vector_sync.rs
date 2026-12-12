//! vector_sync jobs (business-spec ai.vector_search): export the source
//! table at the pinned snapshot (CSV), keep each row's key and source
//! column, embed texts through the AI gateway as the run-as principal (or
//! read the vectors the column holds), and replace the index table's rows
//! in one transaction - one Iceberg commit, so readers see the old index or
//! the new one. Rows with a NULL key or value are skipped and counted.
//! Texts, vectors and the data token never reach the outcome or a log.

use super::executor::{StepFailure, fatal, transient};
use crate::domain::csv::parse_csv;
use crate::domain::job::{ClaimedJob, JobOutcome};
use crate::domain::serving::SourceColumn;
use crate::domain::vector::{
    DataToken, EMBED_BATCH, Embedding, IndexRow, MAX_INDEX_ROWS, VectorSync, VectorSyncError,
    embedded_rows, pick, vector_rows, write_statements,
};
use crate::ports::{CancelSignal, EmbedError, Embedder, ExportRun, ProgressSink, SqlRun, Worker};
use serde_json::{Value, json};
use std::path::Path;

/// The alias lake-worker attaches the job's catalog as.
const ALIAS: &str = "lake";

/// What a vector_sync job runs against.
pub(super) struct VectorJobs<'a> {
    pub(super) worker: &'a dyn Worker,
    pub(super) embedder: &'a dyn Embedder,
}

fn spec_failure(e: VectorSyncError) -> StepFailure {
    fatal(e)
}

fn embed_failure(e: EmbedError) -> StepFailure {
    StepFailure(JobOutcome::failed(e.to_string(), e.retryable))
}

/// Position of `name` among the exported columns.
fn position(columns: &[SourceColumn], name: &str) -> Result<usize, StepFailure> {
    columns
        .iter()
        .position(|c| c.name == name)
        .ok_or_else(|| spec_failure(VectorSyncError::MissingColumn(name.to_string())))
}

impl VectorJobs<'_> {
    pub(super) async fn run(
        &self,
        job: &ClaimedJob,
        work_dir: &Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<Value, StepFailure> {
        let spec = job
            .spec
            .vector_sync
            .clone()
            .ok_or(VectorSyncError::Invalid(
                "the job carries no vector_sync spec",
            ))
            .and_then(VectorSync::validated)
            .map_err(spec_failure)?;
        let index = spec.index().map_err(spec_failure)?;
        let embedding = spec.embedding().map_err(spec_failure)?;
        let (picked, skipped) = self
            .read_source(job, &spec, work_dir, cancel.clone())
            .await?;
        progress.report(&job.job_id, "exported", 0.3);
        let rows = match embedding {
            Embedding::Vectors(d) => vector_rows(picked, d).map_err(spec_failure)?,
            Embedding::Endpoint(endpoint, token) => self.embed_all(picked, endpoint, token).await?,
        };
        progress.report(&job.job_id, "embedded", 0.7);
        let run = SqlRun {
            catalog: spec.index_catalog.clone(),
            statements: write_statements(
                ALIAS,
                &index,
                (&spec.primary_key, spec.text_column()),
                &rows,
            ),
            transaction: true,
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
            limits: job.spec.limits(),
        };
        self.worker.run_sql(&run, cancel).await?;
        Ok(json!({
            "kind": "vector_sync",
            "index_id": spec.index_id,
            "snapshot_id": spec.snapshot_id,
            "indexed_rows": rows.len(),
            "skipped_rows": skipped,
        }))
    }

    /// (key, value) of every source row at the snapshot, and the skipped count.
    async fn read_source(
        &self,
        job: &ClaimedJob,
        spec: &VectorSync,
        work_dir: &Path,
        cancel: CancelSignal,
    ) -> Result<(Vec<(String, String)>, u64), StepFailure> {
        let run = ExportRun {
            catalog: spec.source_catalog.clone(),
            source_table: spec.source_table.clone(),
            snapshot_id: spec.snapshot_id,
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
            path: work_dir.join("vector-source.csv"),
            limits: job.spec.limits(),
        };
        let report = self.worker.export(&run, cancel).await?;
        if report.row_count > MAX_INDEX_ROWS {
            return Err(spec_failure(VectorSyncError::TooLarge(report.row_count)));
        }
        let key = position(&report.columns, &spec.primary_key)?;
        let value = position(&report.columns, &spec.source_column)?;
        let text = tokio::fs::read_to_string(&run.path)
            .await
            .map_err(|e| transient(format!("reading the export: {}", e.kind())))?;
        let rows = parse_csv(&text).map_err(fatal)?;
        Ok(pick(rows, key, value))
    }

    /// Embed every text in batches; one vector per text, in order.
    async fn embed_all(
        &self,
        picked: Vec<(String, String)>,
        endpoint: &str,
        token: &DataToken,
    ) -> Result<Vec<IndexRow>, StepFailure> {
        let mut vectors = Vec::with_capacity(picked.len());
        for batch in picked.chunks(EMBED_BATCH) {
            let texts: Vec<String> = batch.iter().map(|(_, t)| t.clone()).collect();
            let got = self
                .embedder
                .embed(endpoint, token, &texts)
                .await
                .map_err(embed_failure)?;
            if got.len() != texts.len() {
                return Err(fatal("embedding: the gateway returned a different count"));
            }
            vectors.extend(got);
        }
        embedded_rows(picked, vectors).map_err(spec_failure)
    }
}
