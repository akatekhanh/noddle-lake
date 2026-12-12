//! ai.gateway_requests exports (business-spec system_catalog, phase 10):
//! the control plane's system_export job is only the cue and the write
//! token (run as `system`); its rows_json names call ids and workspaces.
//! The rows come from this data plane's payload log, batch by batch, each
//! one MERGE on request_id, then the log is marked exported. Payloads never
//! leave the data plane and never reach the job's summary or the log.

use std::path::Path;

use serde_json::{Value, json};

use super::executor::{StepFailure, fatal, transient};
use crate::domain::gateway_log::{GATEWAY_TABLE, SPOOL_BATCH, cued_workspaces, table_row};
use crate::domain::job::ClaimedJob;
use crate::domain::system::{SystemBatch, SystemExport};
use crate::ports::{CancelSignal, PayloadSpool, SqlRun, Worker};

pub(super) struct GatewayLog<'a> {
    pub worker: &'a dyn Worker,
    /// None: this data plane keeps no payload log.
    pub spool: Option<&'a dyn PayloadSpool>,
    pub alias: &'a str,
}

impl GatewayLog<'_> {
    /// Export every unexported line of the cued workspaces.
    pub(super) async fn run(
        &self,
        job: &ClaimedJob,
        cue: &SystemExport,
        work_dir: &Path,
        cancel: CancelSignal,
    ) -> Result<Value, StepFailure> {
        let workspaces = cued_workspaces(&cue.rows_json).map_err(fatal)?;
        let mut rows = 0usize;
        let Some(spool) = self.spool else {
            return Ok(json!({ "rows": rows, "table": GATEWAY_TABLE }));
        };
        for ws in workspaces {
            loop {
                let batch = spool.read(ws, SPOOL_BATCH).await.map_err(transient)?;
                if batch.lines.is_empty() {
                    break;
                }
                let picked: Vec<Value> = batch
                    .lines
                    .iter()
                    .filter_map(|l| table_row(l, ws))
                    .collect();
                if !picked.is_empty() {
                    rows += picked.len();
                    self.merge((job, cue), picked, work_dir, cancel.clone())
                        .await?;
                }
                spool.commit(&batch.marks).await.map_err(transient)?;
            }
        }
        Ok(json!({ "rows": rows, "table": GATEWAY_TABLE }))
    }

    /// One MERGE of `rows` with the table's columns and key from the cue.
    async fn merge(
        &self,
        (job, cue): (&ClaimedJob, &SystemExport),
        rows: Vec<Value>,
        work_dir: &Path,
        cancel: CancelSignal,
    ) -> Result<(), StepFailure> {
        let export = SystemExport {
            table: cue.table.clone(),
            columns: cue.columns.clone(),
            key_columns: cue.key_columns.clone(),
            rows_json: Value::Array(rows).to_string(),
        };
        let batch = SystemBatch::parse(&export).map_err(fatal)?;
        let run = SqlRun {
            catalog: job.spec.catalog.clone(),
            statements: batch.statements(self.alias),
            transaction: false,
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
            limits: job.spec.limits(),
        };
        self.worker.run_sql(&run, cancel).await?;
        Ok(())
    }
}
