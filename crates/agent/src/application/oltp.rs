//! OLTP jobs (business-spec oltp, ADR-014): provision a database, copy a lake
//! snapshot into a Postgres table (sync_table), and apply Postgres changes to
//! a lake table (change_feed). Postgres is reached only through the
//! OltpProvider port; the lake only through lake-worker as the job's
//! run-as principal.
//!
//! Change feed order (exactly once in effect, AC-OLTP-02):
//! 1. ensure the publication and slot (pgoutput, core logical decoding);
//! 2. read the LSN the lake table holds (table property, `domain::feed`);
//! 3. peek - not consume - whole transactions from the slot;
//! 4. plan: skip transactions ending at or before that LSN, keep each key's
//!    last state;
//! 5. one lake commit: MERGE plus the new LSN;
//! 6. only then advance the slot.
//!
//! A crash between 5 and 6 leaves the slot behind the lake; the next run
//! peeks the same transactions, skips them in step 4, and advances.

use lake_oltp::domain::{PgColumn, PgTable, check_ident, plan, postgres_type};
use lake_oltp::ports::{FeedSource, OltpError, OltpProvider, TableLoad};
use serde_json::{Value, json};

use super::executor::{StepFailure, fatal, transient};
use crate::domain::feed::{LakeTable, apply_statements, committed_lsn, describe_statements};
use crate::domain::job::{ChangeFeed, ClaimedJob, OltpProvision, SyncTable};
use crate::domain::serving::MartComment;
use crate::ports::{
    CancelSignal, DescribeRun, ExportRun, FaultHook, ProgressSink, SqlRun, TableDirectory, Worker,
};

/// Messages read from the slot per run; whole transactions always.
const MAX_CHANGES: u32 = 10_000;
/// The alias lake-worker attaches the catalog as.
const ALIAS: &str = "lake";

impl From<OltpError> for StepFailure {
    fn from(e: OltpError) -> Self {
        match e {
            OltpError::Unavailable(_) => transient(e),
            OltpError::Refused(_) => fatal(e),
        }
    }
}

/// The ports one OLTP job uses.
pub(super) struct OltpJobs<'a> {
    pub worker: &'a dyn Worker,
    pub tables: &'a dyn TableDirectory,
    pub provider: &'a dyn OltpProvider,
    pub faults: &'a dyn FaultHook,
}

fn spec<'a, T>(part: Option<&'a T>, kind: &str) -> Result<&'a T, StepFailure> {
    part.ok_or_else(|| fatal(format!("{kind} job carries no {kind} spec")))
}

impl OltpJobs<'_> {
    /// CREATE (or DROP) the instance's database.
    pub async fn provision(&self, job: &ClaimedJob) -> Result<Value, StepFailure> {
        let p: &OltpProvision = spec(job.spec.oltp_provision.as_ref(), "oltp_provision")?;
        check_ident(&p.database).map_err(fatal)?;
        if p.drop {
            self.provider.drop_database(&p.database).await?;
        } else {
            self.provider.provision(&p.database).await?;
        }
        Ok(json!({ "kind": "oltp_provision", "database": p.database, "dropped": p.drop }))
    }

    /// Export the source at exactly the pinned snapshot (under the worker's
    /// lockdown), then swap it into Postgres in one transaction.
    pub async fn sync_table(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
        progress: &dyn ProgressSink,
    ) -> Result<Value, StepFailure> {
        let sync: &SyncTable = spec(job.spec.sync_table.as_ref(), "sync_table")?;
        let target = PgTable::parse(&sync.target_table).map_err(fatal)?;
        check_ident(&sync.database).map_err(fatal)?;
        let source_table_id = self
            .tables
            .table_id(&sync.source_table, &job.spec.catalog_token)
            .await
            .map_err(transient)?;
        let run = ExportRun {
            catalog: job.spec.catalog.clone(),
            source_table: sync.source_table.clone(),
            snapshot_id: sync.snapshot_id,
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
            path: work_dir.join("synced.csv"),
        };
        let export = self.worker.export(&run, cancel).await?;
        progress.report(&job.job_id, "exported", 0.5);
        let mut columns = Vec::with_capacity(export.columns.len());
        for column in &export.columns {
            columns.push(PgColumn {
                name: column.name.clone(),
                pg_type: postgres_type(&column.duckdb_type).map_err(fatal)?,
            });
        }
        let comment = MartComment {
            source_table_id,
            snapshot_id: sync.snapshot_id,
        };
        let load = TableLoad {
            target,
            columns,
            csv_path: run.path,
            comment: comment.to_json(),
            staging_suffix: job.job_id.clone(),
        };
        let mut session = self.provider.connect(&sync.database).await?;
        let rows = session.replace_table(&load).await?;
        Ok(json!({
            "kind": "sync_table",
            "synced_table_id": sync.synced_table_id,
            "snapshot_id": sync.snapshot_id,
            "rows": rows,
        }))
    }

    /// Apply every change committed since the LSN the lake table holds.
    pub async fn change_feed(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
    ) -> Result<Value, StepFailure> {
        let feed: &ChangeFeed = spec(job.spec.change_feed.as_ref(), "change_feed")?;
        let source = FeedSource {
            table: PgTable::parse(&feed.source_table).map_err(fatal)?,
            slot: feed.slot_name.clone(),
        };
        check_ident(&feed.slot_name).map_err(fatal)?;
        let target = LakeTable::parse(&feed.target_table, &job.spec.catalog).map_err(fatal)?;
        let mut session = self.provider.connect(&feed.database).await?;
        session.ensure_feed(&source).await?;
        let describe = DescribeRun {
            catalog: job.spec.catalog.clone(),
            statements: describe_statements(ALIAS, &target),
            token: job.spec.catalog_token.clone(),
            work_dir: work_dir.to_path_buf(),
        };
        let state = self.worker.describe(&describe, cancel.clone()).await?;
        let committed = committed_lsn(&state.properties).map_err(fatal)?;
        let messages = session.peek_changes(&source, MAX_CHANGES).await?;
        let batch = plan(&source.table, committed, &messages).map_err(fatal)?;
        if batch.has_changes() {
            let run = SqlRun {
                catalog: job.spec.catalog.clone(),
                statements: apply_statements(ALIAS, &target, &state.columns, &batch)
                    .map_err(fatal)?,
                transaction: true,
                token: job.spec.catalog_token.clone(),
                work_dir: work_dir.to_path_buf(),
            };
            self.worker.run_sql(&run, cancel).await?;
            self.faults.after_lake_commit();
        }
        if let Some(upto) = batch.advance_to {
            session.advance_slot(&source, upto).await?;
        }
        Ok(json!({
            "kind": "change_feed",
            "change_feed_id": feed.change_feed_id,
            "lsn": batch.commit_lsn.to_string(),
            "applied_transactions": batch.applied_transactions,
            "skipped_transactions": batch.skipped_transactions,
            "rows": batch.rows.len(),
            "truncated": batch.truncate,
        }))
    }
}
