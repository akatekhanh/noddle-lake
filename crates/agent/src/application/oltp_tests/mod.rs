//! OLTP jobs against in-memory fakes of the worker and the OltpProvider:
//! the order of the change feed's steps, and what a replay after a crash does.
//! Backfill and cleanup jobs are in `backfill`.

mod backfill;
mod daily;

use super::executor::JobExecutor;
use crate::domain::job::{
    CatalogToken, ChangeFeed, ClaimedJob, JobKind, JobOutcome, JobSpec, OltpProvision, SyncTable,
};
use crate::domain::serving::SourceColumn;
use crate::ports::*;
use lake_oltp::domain::Lsn;
use lake_oltp::domain::PgTable;
use lake_oltp::domain::pgoutput::encode::{begin, commit, insert, relation, text, update};
use lake_oltp::ports::{FeedSource, OltpError, OltpProvider, OltpSession, SourceRow, TableLoad};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The shared world of one test: what happened, in order, plus the lake's
/// committed LSN, the slot's position and the transactions in the WAL.
#[derive(Default)]
struct World {
    events: Vec<String>,
    lake_lsn: Option<String>,
    lake_commits: usize,
    slot: Lsn,
    /// (end LSN, messages) per committed source transaction.
    wal: Vec<(u64, Vec<Vec<u8>>)>,
    advance_fails: bool,
    loads: Vec<TableLoad>,
    /// The slot marker of a finished backfill (table property).
    lake_slot: Option<String>,
    /// Rows of the source table, and how far the open snapshot has read.
    source: Vec<SourceRow>,
    read: usize,
    database_exists: bool,
}

type Shared = Arc<Mutex<World>>;

struct LakeWorker(Shared);

#[async_trait::async_trait]
impl Worker for LakeWorker {
    async fn run_sql(&self, run: &SqlRun, _: CancelSignal) -> Result<SqlReport, WorkerError> {
        assert!(run.transaction, "one apply is one commit");
        let last = run.statements.last().cloned().unwrap_or_default();
        let quoted = |key: &str| {
            last.split(&format!("'{key}': '"))
                .nth(1)
                .and_then(|rest| rest.split('\'').next())
                .map(str::to_string)
        };
        let (lsn, slot) = (
            quoted("noddle.change-feed.lsn"),
            quoted("noddle.change-feed.slot"),
        );
        let mut parts = Vec::new();
        for st in &run.statements {
            if st.starts_with("DELETE") {
                parts.push("delete".to_string());
            } else if st.starts_with("INSERT") {
                parts.push(format!("insert {}", st.matches("), (").count() + 1));
            }
        }
        if slot.is_some() {
            parts.push("mark".into());
        }
        let mut w = self.0.lock().unwrap();
        w.events.push(if parts.is_empty() {
            format!("lake commit {}", lsn.clone().unwrap_or_default())
        } else {
            format!("lake {}", parts.join("+"))
        });
        if lsn.is_some() {
            w.lake_lsn = lsn;
        }
        if slot.is_some() {
            w.lake_slot = slot;
        }
        w.lake_commits += 1;
        Ok(SqlReport {
            attempts: 1,
            row_counts: vec![],
        })
    }
    async fn export(&self, run: &ExportRun, _: CancelSignal) -> Result<ExportReport, WorkerError> {
        assert_eq!(run.snapshot_id, 7);
        assert!(run.path.to_string_lossy().ends_with(".csv"));
        self.0.lock().unwrap().events.push("export".into());
        Ok(ExportReport {
            columns: vec![SourceColumn {
                name: "amount".into(),
                duckdb_type: "DECIMAL(10,2)".into(),
                nullable: true,
            }],
            row_count: 2,
        })
    }
    async fn describe(&self, _: &DescribeRun, _: CancelSignal) -> Result<TargetState, WorkerError> {
        let mut w = self.0.lock().unwrap();
        w.events.push("describe".into());
        let mut properties = BTreeMap::new();
        if let Some(lsn) = &w.lake_lsn {
            properties.insert("noddle.change-feed.lsn".to_string(), lsn.clone());
        }
        if let Some(slot) = &w.lake_slot {
            properties.insert("noddle.change-feed.slot".to_string(), slot.clone());
        }
        let col = |name: &str, t: &str| SourceColumn {
            name: name.into(),
            duckdb_type: t.into(),
            nullable: true,
        };
        Ok(TargetState {
            columns: vec![col("id", "INTEGER"), col("v", "VARCHAR")],
            properties,
        })
    }
    async fn discard(&self, _: &Path) {}
}

struct FakeOltp(Shared);
struct FakeSession(Shared);

#[async_trait::async_trait]
impl OltpProvider for FakeOltp {
    async fn provision(&self, database: &str) -> Result<(), OltpError> {
        self.0
            .lock()
            .unwrap()
            .events
            .push(format!("create {database}"));
        Ok(())
    }
    async fn drop_database(&self, database: &str) -> Result<(), OltpError> {
        self.0
            .lock()
            .unwrap()
            .events
            .push(format!("drop {database}"));
        Ok(())
    }
    async fn exists(&self, _: &str) -> Result<bool, OltpError> {
        Ok(self.0.lock().unwrap().database_exists)
    }
    async fn connect(&self, _: &str) -> Result<Box<dyn OltpSession>, OltpError> {
        Ok(Box::new(FakeSession(self.0.clone())))
    }
}

#[async_trait::async_trait]
impl OltpSession for FakeSession {
    async fn replace_table(&mut self, load: &TableLoad) -> Result<u64, OltpError> {
        let mut w = self.0.lock().unwrap();
        w.events.push("replace".into());
        w.loads.push(load.clone());
        Ok(2)
    }
    async fn ensure_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        assert_eq!(feed.slot, "noddle_feed_1");
        self.0.lock().unwrap().events.push("ensure".into());
        Ok(())
    }
    async fn peek_changes(&mut self, _: &FeedSource, _: u32) -> Result<Vec<Vec<u8>>, OltpError> {
        let mut w = self.0.lock().unwrap();
        w.events.push("peek".into());
        let slot = w.slot;
        let mut out = Vec::new();
        for (end, messages) in &w.wal {
            if Lsn(*end) > slot {
                out.extend(messages.iter().cloned());
            }
        }
        Ok(out)
    }
    async fn advance_slot(&mut self, _: &FeedSource, upto: Lsn) -> Result<(), OltpError> {
        let mut w = self.0.lock().unwrap();
        if w.advance_fails {
            return Err(OltpError::Unavailable("advance: connection failed".into()));
        }
        w.events.push(format!("advance {upto}"));
        w.slot = upto;
        Ok(())
    }
    async fn lock_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        assert_eq!(feed.slot, "noddle_feed_1");
        self.0.lock().unwrap().events.push("lock".into());
        Ok(())
    }
    async fn open_snapshot(&mut self, table: &PgTable) -> Result<Vec<String>, OltpError> {
        assert_eq!(table.to_string(), "public.orders");
        let mut w = self.0.lock().unwrap();
        w.events.push("snapshot".into());
        w.read = 0;
        Ok(vec!["id".into(), "v".into()])
    }
    async fn fetch_snapshot(&mut self, max_rows: u32) -> Result<Vec<SourceRow>, OltpError> {
        let mut w = self.0.lock().unwrap();
        let from = w.read.min(w.source.len());
        let to = (from + max_rows as usize).min(w.source.len());
        w.read = to;
        Ok(w.source[from..to].to_vec())
    }
    async fn close_snapshot(&mut self) -> Result<(), OltpError> {
        self.0.lock().unwrap().events.push("close".into());
        Ok(())
    }
    async fn drop_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        let event = format!("drop slot {}", feed.slot);
        self.0.lock().unwrap().events.push(event);
        Ok(())
    }
    async fn drop_table(&mut self, table: &PgTable) -> Result<(), OltpError> {
        let event = format!("drop table {table}");
        self.0.lock().unwrap().events.push(event);
        Ok(())
    }
}

struct NoProgress;

impl ProgressSink for NoProgress {
    fn report(&self, _: &str, _: &str, _: f64) {}
}

struct Tables;

#[async_trait::async_trait]
impl TableDirectory for Tables {
    async fn table_id(&self, _: &str, _: &CatalogToken) -> Result<String, DirectoryError> {
        Ok("table-9".into())
    }
}

#[derive(Default)]
struct NoServing;

#[async_trait::async_trait]
impl ServingStore for NoServing {
    async fn ensure_workspace(
        &self,
        _: &crate::domain::serving::WorkspaceDatabase,
    ) -> Result<(), ServingError> {
        Ok(())
    }
    async fn replace_mart(&self, _: &MartLoad) -> Result<u64, ServingError> {
        Ok(0)
    }
}

fn executor(world: &Shared) -> JobExecutor {
    JobExecutor::new(
        Arc::new(LakeWorker(world.clone())),
        Arc::new(NoServing),
        Arc::new(Tables),
        std::env::temp_dir(),
    )
    .with_oltp(Arc::new(FakeOltp(world.clone())))
}

fn job(kind: JobKind) -> ClaimedJob {
    let spec = JobSpec {
        kind,
        run_as: "creator".into(),
        workspace_id: "0b1c2d3e-0000-4000-8000-00000000abcd".into(),
        catalog: "sales".into(),
        sql: String::new(),
        serve_copy: None,
        catalog_token: CatalogToken::new("job:t"),
        sync_table: Some(SyncTable {
            synced_table_id: "st1".into(),
            source_table: "sales.s1.orders".into(),
            snapshot_id: 7,
            database: "db_1".into(),
            target_table: "app.orders".into(),
            drop: false,
        }),
        change_feed: Some(ChangeFeed {
            change_feed_id: "f1".into(),
            database: "db_1".into(),
            source_table: "public.orders".into(),
            target_table: "sales.s1.orders".into(),
            slot_name: "noddle_feed_1".into(),
            drop: false,
            backfill: false,
        }),
        oltp_provision: Some(OltpProvision {
            database: "db_1".into(),
            drop: false,
            backup_id: String::new(),
        }),
        system_export: None,
        compute: None,
        vector_sync: None,
        stream_ingest: None,
        workspace_purge: None,
        ai: None,
    };
    ClaimedJob {
        job_id: "j1".into(),
        attempt: 1,
        spec,
    }
}

fn no_cancel() -> CancelSignal {
    tokio::sync::watch::channel(false).1
}

/// Two source transactions: insert 1 and 2 (ends 0/100), update 1 (ends 0/200).
fn wal() -> Vec<(u64, Vec<Vec<u8>>)> {
    let rel = || relation(5, "public", "orders", &[("id", true), ("v", false)]);
    vec![
        (
            0x100,
            vec![
                begin(),
                rel(),
                insert(5, &[text("1"), text("a")]),
                insert(5, &[text("2"), text("b")]),
                commit(0x100),
            ],
        ),
        (
            0x200,
            vec![
                begin(),
                rel(),
                update(5, None, &[text("1"), text("a2")]),
                commit(0x200),
            ],
        ),
    ]
}

async fn run(world: &Shared, kind: JobKind) -> JobOutcome {
    executor(world)
        .execute(&job(kind), no_cancel(), &NoProgress)
        .await
}

// covers("AC-OLTP-02")
#[tokio::test]
async fn the_slot_advances_only_after_the_lake_commit() {
    let world: Shared = Arc::default();
    world.lock().unwrap().wal = wal();
    let out = run(&world, JobKind::ChangeFeed).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert_eq!(summary["lsn"], "0/200");
    assert_eq!(summary["applied_transactions"], 2);
    let w = world.lock().unwrap();
    assert_eq!(
        w.events,
        vec![
            "lock",
            "ensure",
            "describe",
            "peek",
            "lake commit 0/200",
            "advance 0/200"
        ]
    );
}

// covers("AC-OLTP-02")
#[tokio::test]
async fn a_replay_after_a_crash_between_commit_and_advance_changes_nothing() {
    let world: Shared = Arc::default();
    {
        let mut w = world.lock().unwrap();
        w.wal = wal();
        w.advance_fails = true;
    }
    let out = run(&world, JobKind::ChangeFeed).await;
    assert!(
        matches!(
            out,
            JobOutcome::Failed {
                retryable: true,
                ..
            }
        ),
        "{out:?}"
    );
    {
        let mut w = world.lock().unwrap();
        assert_eq!((w.lake_commits, w.slot), (1, Lsn::ZERO));
        w.advance_fails = false;
        w.events.clear();
    }
    let out = run(&world, JobKind::ChangeFeed).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert_eq!(summary["skipped_transactions"], 2);
    let w = world.lock().unwrap();
    assert_eq!(w.lake_commits, 1, "the replay commits nothing to the lake");
    assert_eq!(w.lake_lsn.as_deref(), Some("0/200"));
    assert_eq!(
        w.events,
        vec!["lock", "ensure", "describe", "peek", "advance 0/200"]
    );
}

#[tokio::test]
async fn sync_table_swaps_the_snapshot_in_with_its_source_in_the_comment() {
    let world: Shared = Arc::default();
    let out = run(&world, JobKind::SyncTable).await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    let w = world.lock().unwrap();
    assert_eq!(w.events, vec!["export", "replace"]);
    let load = &w.loads[0];
    assert_eq!(load.target.to_string(), "app.orders");
    assert_eq!(load.columns[0].pg_type, "numeric(10,2)");
    let comment: serde_json::Value = serde_json::from_str(&load.comment).unwrap();
    assert_eq!(
        comment,
        serde_json::json!({"source_table_id": "table-9", "snapshot_id": 7})
    );
}

#[tokio::test]
async fn provision_creates_or_drops_and_refuses_bad_names() {
    let world: Shared = Arc::default();
    assert!(matches!(
        run(&world, JobKind::OltpProvision).await,
        JobOutcome::Succeeded { .. }
    ));
    let mut drop = job(JobKind::OltpProvision);
    if let Some(p) = drop.spec.oltp_provision.as_mut() {
        p.drop = true;
    }
    executor(&world)
        .execute(&drop, no_cancel(), &NoProgress)
        .await;
    assert_eq!(
        world.lock().unwrap().events,
        vec!["create db_1", "drop db_1"]
    );
    let mut bad = job(JobKind::OltpProvision);
    if let Some(p) = bad.spec.oltp_provision.as_mut() {
        p.database = "x; DROP".into();
    }
    let out = executor(&world)
        .execute(&bad, no_cancel(), &NoProgress)
        .await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
}
