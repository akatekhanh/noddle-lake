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
//!
//! Every run holds the feed's lock (`OltpSession::lock_feed`) from before
//! step 1 to the end, so runs of one feed - and its cleanup - never overlap.
//!
//! Backfill (AC-OLTP-04), between steps 2 and 3 on a new feed's first run:
//! a. the slot exists (step 1), so every transaction it will not decode
//!    committed before
//! b. a REPEATABLE READ snapshot of the source, copied into the lake in
//!    batches (first commit: DELETE everything; last: the slot marker and
//!    LSN 0/0);
//! c. steps 3-6 then apply the slot's whole backlog. A transaction both in
//!    the snapshot and in the slot is applied again; the MERGE keeps each
//!    key's last state, so it lands once in effect. Rows changed during the
//!    copy are in the slot, so none is missed.

use std::time::Duration;

use lake_oltp::domain::{Lsn, PgColumn, PgTable, check_ident, plan, postgres_type};
use lake_oltp::ports::{FeedSource, OltpError, OltpProvider, OltpSession, TableLoad};
use serde_json::{Value, json};

use super::executor::{StepFailure, fatal, transient};
use crate::domain::feed::{
    BackfillBatch, LakeTable, apply_statements, backfill_statements, committed_lsn,
    describe_statements, needs_backfill,
};
use crate::domain::job::{ChangeFeed, ClaimedJob, OltpProvision, SyncTable};
use crate::domain::serving::{MartComment, SourceColumn};
use crate::ports::{
    CancelSignal, DescribeRun, ExportRun, FaultHook, ProgressSink, SqlRun, TableDirectory, Worker,
};

/// Messages read from the slot per run; whole transactions always.
const MAX_CHANGES: u32 = 10_000;
/// Source rows per backfill commit; only one batch is in memory at a time.
const BACKFILL_BATCH: u32 = 2_000;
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
        if sync.drop {
            return self.drop_synced(sync, &target).await;
        }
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
            limits: job.spec.limits(),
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

    /// Cleanup of a deleted synced table: drop its Postgres table, if the
    /// database is still there.
    async fn drop_synced(&self, sync: &SyncTable, target: &PgTable) -> Result<Value, StepFailure> {
        let present = self.provider.exists(&sync.database).await?;
        if present {
            let mut session = self.provider.connect(&sync.database).await?;
            session.drop_table(target).await?;
        }
        Ok(json!({
            "kind": "sync_table",
            "synced_table_id": sync.synced_table_id,
            "dropped": present,
        }))
    }

    /// Cleanup of a deleted feed: drop its slot and publication, if the
    /// database is still there (its own drop removes both otherwise).
    async fn drop_feed(
        &self,
        feed: &ChangeFeed,
        source: &FeedSource,
    ) -> Result<Value, StepFailure> {
        let present = self.provider.exists(&feed.database).await?;
        if present {
            let mut session = self.provider.connect(&feed.database).await?;
            session.drop_feed(source).await?;
        }
        Ok(json!({
            "kind": "change_feed",
            "change_feed_id": feed.change_feed_id,
            "dropped": present,
        }))
    }

    /// Apply every change committed since the LSN the lake table holds,
    /// after a backfill on a new feed's first run.
    pub async fn change_feed(
        &self,
        job: &ClaimedJob,
        work_dir: &std::path::Path,
        cancel: CancelSignal,
    ) -> Result<Value, StepFailure> {
        let feed: &ChangeFeed = spec(job.spec.change_feed.as_ref(), "change_feed")?;
        check_ident(&feed.slot_name).map_err(fatal)?;
        check_ident(&feed.database).map_err(fatal)?;
        let source = FeedSource {
            table: PgTable::parse(&feed.source_table).map_err(fatal)?,
            slot: feed.slot_name.clone(),
        };
        if feed.drop {
            return self.drop_feed(feed, &source).await;
        }
        let run = FeedRun {
            job,
            work_dir,
            cancel,
            target: LakeTable::parse(&feed.target_table, &job.spec.catalog).map_err(fatal)?,
        };
        let mut session = self.provider.connect(&feed.database).await?;
        session.lock_feed(&source).await?;
        session.ensure_feed(&source).await?;
        let state = self
            .worker
            .describe(&run.describe(), run.cancel.clone())
            .await?;
        let (committed, backfilled) =
            if needs_backfill(&state.properties, &feed.slot_name, feed.backfill) {
                let rows = self
                    .backfill(session.as_mut(), &run, &source, &state.columns)
                    .await?;
                (Lsn::ZERO, Some(rows))
            } else {
                (committed_lsn(&state.properties).map_err(fatal)?, None)
            };
        let mut summary = self
            .apply(session.as_mut(), &run, &source, (committed, &state.columns))
            .await?;
        summary["change_feed_id"] = json!(feed.change_feed_id);
        summary["backfilled_rows"] = json!(backfilled);
        Ok(summary)
    }

    /// Steps 3-6: peek, plan, one lake commit, then advance the slot.
    async fn apply(
        &self,
        session: &mut dyn OltpSession,
        run: &FeedRun<'_>,
        source: &FeedSource,
        (committed, columns): (Lsn, &[SourceColumn]),
    ) -> Result<Value, StepFailure> {
        let messages = session.peek_changes(source, MAX_CHANGES).await?;
        let batch = plan(&source.table, committed, &messages).map_err(fatal)?;
        if batch.has_changes() {
            let statements =
                apply_statements(ALIAS, &run.target, columns, &batch).map_err(fatal)?;
            self.worker
                .run_sql(&run.sql(statements), run.cancel.clone())
                .await?;
            self.faults.after_lake_commit();
        }
        if let Some(upto) = batch.advance_to {
            session.advance_slot(source, upto).await?;
        }
        Ok(json!({
            "kind": "change_feed",
            "lsn": batch.commit_lsn.to_string(),
            "applied_transactions": batch.applied_transactions,
            "skipped_transactions": batch.skipped_transactions,
            "rows": batch.rows.len(),
            "truncated": batch.truncate,
        }))
    }

    /// Steps a-b: copy the snapshot in batches; returns the rows copied.
    async fn backfill(
        &self,
        session: &mut dyn OltpSession,
        run: &FeedRun<'_>,
        source: &FeedSource,
        lake_columns: &[SourceColumn],
    ) -> Result<u64, StepFailure> {
        self.pause().await;
        let columns = session.open_snapshot(&source.table).await?;
        let (mut first, mut copied) = (true, 0u64);
        loop {
            let rows = session.fetch_snapshot(BACKFILL_BATCH).await?;
            let last = rows.len() < BACKFILL_BATCH as usize;
            let batch = BackfillBatch {
                columns: &columns,
                rows: &rows,
                first,
                done: last.then_some(source.slot.as_str()),
            };
            let statements =
                backfill_statements(ALIAS, &run.target, lake_columns, &batch).map_err(fatal)?;
            self.worker
                .run_sql(&run.sql(statements), run.cancel.clone())
                .await?;
            copied += u64::try_from(rows.len()).unwrap_or(u64::MAX);
            first = false;
            if last {
                break;
            }
            self.pause().await;
        }
        session.close_snapshot().await?;
        Ok(copied)
    }

    /// The e2e pause inside a backfill (none in production).
    async fn pause(&self) {
        let pause = self.faults.backfill_pause();
        if pause > Duration::ZERO {
            tokio::time::sleep(pause).await;
        }
    }
}

/// What every worker call of one feed run shares.
struct FeedRun<'a> {
    job: &'a ClaimedJob,
    work_dir: &'a std::path::Path,
    cancel: CancelSignal,
    target: LakeTable,
}

impl FeedRun<'_> {
    fn describe(&self) -> DescribeRun {
        DescribeRun {
            catalog: self.job.spec.catalog.clone(),
            statements: describe_statements(ALIAS, &self.target),
            token: self.job.spec.catalog_token.clone(),
            work_dir: self.work_dir.to_path_buf(),
        }
    }

    /// One worker transaction: one Iceberg commit.
    fn sql(&self, statements: Vec<String>) -> SqlRun {
        SqlRun {
            catalog: self.job.spec.catalog.clone(),
            statements,
            transaction: true,
            token: self.job.spec.catalog_token.clone(),
            work_dir: self.work_dir.to_path_buf(),
            limits: self.job.spec.limits(),
        }
    }
}
