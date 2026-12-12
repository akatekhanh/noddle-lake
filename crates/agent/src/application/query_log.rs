//! query.history exports (business-spec system_catalog and insights): the
//! control plane's system_export job is only the cue and the write token
//! (run as `system`); its rows_json names statement ids, workspaces and
//! start times. The rows, statement text included, come from the query
//! gateway's statement log in this data plane, a batch per MERGE on
//! statement_id. Texts never leave the data plane and never reach the
//! job's summary or the log. A cued statement missing from the log (another
//! data plane's gateway, a lost log) is counted, not retried.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};
use uuid::Uuid;

use super::executor::{StepFailure, fatal, transient};
use crate::domain::job::ClaimedJob;
use crate::domain::query_history::{HISTORY_TABLE, cued_statements, history_row};
use crate::domain::system::{SystemBatch, SystemExport};
use crate::ports::{CancelSignal, SqlRun, StatementArchive, Worker};

/// Statements per MERGE (texts make statements large).
const ROWS_PER_MERGE: usize = 200;

/// A row's event time (RFC 3339 in UTC with microseconds, so the text
/// orders like the instant).
fn event_time(row: &Value) -> &str {
    row.get("event_time").and_then(Value::as_str).unwrap_or("")
}

pub(super) struct QueryLog<'a> {
    pub worker: &'a dyn Worker,
    /// None: this data plane keeps no statement log.
    pub archive: Option<&'a dyn StatementArchive>,
    pub alias: &'a str,
}

impl QueryLog<'_> {
    /// Export the cued statements found in the statement log.
    pub(super) async fn run(
        &self,
        job: &ClaimedJob,
        cue: &SystemExport,
        work_dir: &Path,
        cancel: CancelSignal,
    ) -> Result<Value, StepFailure> {
        let wanted = cued_statements(&cue.rows_json).map_err(fatal)?;
        let Some(archive) = self.archive else {
            let missing = wanted.statements.len();
            return Ok(json!({ "rows": 0, "missing": missing, "table": HISTORY_TABLE }));
        };
        let ids: BTreeSet<Uuid> = wanted.statements.keys().copied().collect();
        let lines = archive
            .lines_of(&ids, wanted.since_ms)
            .await
            .map_err(transient)?;
        // The latest finish of a statement wins (a retried job's attempts
        // may be logged by different agents, in different files); on a tie,
        // the line logged last.
        let mut rows: std::collections::BTreeMap<Uuid, Value> = std::collections::BTreeMap::new();
        for line in &lines {
            if let Some((id, row)) = history_row(line, &wanted) {
                let older = rows
                    .get(&id)
                    .is_some_and(|kept| event_time(kept) > event_time(&row));
                if !older {
                    rows.insert(id, row);
                }
            }
        }
        let found = rows.len();
        let rows: Vec<Value> = rows.into_values().collect();
        for chunk in rows.chunks(ROWS_PER_MERGE) {
            let rows = chunk.to_vec();
            self.merge_rows((job, cue), rows, work_dir, cancel.clone())
                .await?;
        }
        Ok(json!({
            "rows": found,
            "missing": ids.len() - found,
            "table": HISTORY_TABLE,
        }))
    }

    /// One MERGE of `rows` into the cue's table, with the cue's columns and
    /// key (ai.gateway_requests runs the same step in `gateway_log`).
    async fn merge_rows(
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
