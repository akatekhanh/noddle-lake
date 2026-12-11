//! Application services against in-memory port fakes.

use super::dispatcher::{Action, Dispatcher};
use super::executor::JobExecutor;
use super::protocol::{Inbound, Outbound};
use crate::domain::job::{CatalogToken, ClaimedJob, JobKind, JobOutcome, JobSpec, ServeCopy};
use crate::domain::serving::{SourceColumn, WorkspaceDatabase};
use crate::ports::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

const WS: &str = "0b1c2d3e-0000-4000-8000-00000000abcd";

fn spec(kind: JobKind) -> JobSpec {
    JobSpec {
        kind,
        run_as: "alice".into(),
        workspace_id: WS.into(),
        catalog: "sales".into(),
        sql: "SELECT 1".into(),
        serve_copy: Some(ServeCopy {
            mart_id: "m1".into(),
            source_table: "sales.s1.orders".into(),
            snapshot_id: 42,
            target_table: "orders_daily".into(),
        }),
        catalog_token: CatalogToken::new("job:t"),
        sync_table: None,
        change_feed: None,
        oltp_provision: None,
    }
}

fn claimed(id: &str, kind: JobKind) -> ClaimedJob {
    ClaimedJob {
        job_id: id.into(),
        attempt: 1,
        spec: spec(kind),
    }
}

fn offer(id: &str) -> Inbound {
    Inbound::Offer {
        job_id: id.into(),
        kind: "sql".into(),
    }
}

#[test]
fn claims_only_within_free_slots() {
    let mut d = Dispatcher::new(1, "t");
    assert!(matches!(d.hello(), Outbound::Hello { free_slots: 1, .. }));
    assert_eq!(d.on_message(offer("a")).len(), 1);
    assert!(
        d.on_message(offer("b")).is_empty(),
        "slot taken by the claim"
    );
    let won = d.on_message(Inbound::ClaimResult {
        job_id: "a".into(),
        granted: true,
        job: Some(Box::new(claimed("a", JobKind::Sql))),
    });
    assert!(matches!(won.as_slice(), [Action::Start(_)]));
    assert_eq!(
        d.heartbeat(),
        Outbound::Heartbeat {
            running_job_ids: vec!["a".into()],
            free_slots: 0
        }
    );
    let done = d.on_finished(
        "a",
        JobOutcome::Succeeded {
            summary: serde_json::json!({}),
        },
    );
    assert!(matches!(done, Some(Outbound::Complete { .. })));
    assert_eq!(d.free_slots(), 1);
}

#[test]
fn oltp_kinds_are_announced_and_claimed_only_when_configured() {
    let mut d = Dispatcher::new(1, "t").with_kinds(vec![JobKind::Sql]);
    let Outbound::Hello { capabilities, .. } = d.hello() else {
        panic!("hello")
    };
    assert_eq!(capabilities, vec![JobKind::Sql]);
    let sync = Inbound::Offer {
        job_id: "s".into(),
        kind: "sync_table".into(),
    };
    assert!(d.on_message(sync).is_empty());
    let ex = executor(FakeWorker::default(), Arc::default());
    assert!(!ex.kinds().contains(&JobKind::ChangeFeed));
}

#[test]
fn lost_claims_free_the_slot_and_unknown_kinds_are_ignored() {
    let mut d = Dispatcher::new(1, "t");
    d.on_message(offer("a"));
    let lost = d.on_message(Inbound::ClaimResult {
        job_id: "a".into(),
        granted: false,
        job: None,
    });
    assert!(lost.is_empty());
    assert_eq!(d.free_slots(), 1);
    let odd = Inbound::Offer {
        job_id: "x".into(),
        kind: "teleport".into(),
    };
    assert!(d.on_message(odd).is_empty());
}

#[test]
fn cancel_reaches_only_running_jobs_and_reports_nothing() {
    let mut d = Dispatcher::new(2, "t");
    assert!(
        d.on_message(Inbound::Cancel { job_id: "a".into() })
            .is_empty()
    );
    d.on_message(offer("a"));
    d.on_message(Inbound::ClaimResult {
        job_id: "a".into(),
        granted: true,
        job: Some(Box::new(claimed("a", JobKind::Sql))),
    });
    let cancel = d.on_message(Inbound::Cancel { job_id: "a".into() });
    assert_eq!(cancel, vec![Action::Cancel("a".into())]);
    assert_eq!(d.on_finished("a", JobOutcome::Cancelled), None);
}

#[derive(Default)]
struct FakeWorker {
    fail: Option<WorkerErrorKind>,
}

#[async_trait::async_trait]
impl Worker for FakeWorker {
    async fn run_sql(&self, _: &SqlRun, _: CancelSignal) -> Result<SqlReport, WorkerError> {
        match self.fail {
            Some(kind) => Err(WorkerError {
                kind,
                category: "Conversion Error".into(),
            }),
            None => Ok(SqlReport {
                attempts: 1,
                row_counts: vec![3],
            }),
        }
    }
    async fn export(&self, run: &ExportRun, _: CancelSignal) -> Result<ExportReport, WorkerError> {
        assert_eq!(run.snapshot_id, 42);
        Ok(ExportReport {
            columns: vec![SourceColumn {
                name: "id".into(),
                duckdb_type: "INTEGER".into(),
                nullable: true,
            }],
            row_count: 3,
        })
    }
    async fn describe(&self, _: &DescribeRun, _: CancelSignal) -> Result<TargetState, WorkerError> {
        Ok(TargetState::default())
    }
    async fn discard(&self, _: &Path) {}
}

#[derive(Default)]
struct FakeServing {
    loads: Mutex<Vec<MartLoad>>,
    workspaces: Mutex<Vec<WorkspaceDatabase>>,
}

#[async_trait::async_trait]
impl ServingStore for FakeServing {
    async fn ensure_workspace(&self, w: &WorkspaceDatabase) -> Result<(), ServingError> {
        self.workspaces.lock().unwrap().push(w.clone());
        Ok(())
    }
    async fn replace_mart(&self, load: &MartLoad) -> Result<u64, ServingError> {
        self.loads.lock().unwrap().push(load.clone());
        Ok(3)
    }
}

struct FakeTables;

#[async_trait::async_trait]
impl TableDirectory for FakeTables {
    async fn table_id(&self, _: &str, _: &CatalogToken) -> Result<String, DirectoryError> {
        Ok("table-1".into())
    }
}

struct NoProgress;

impl ProgressSink for NoProgress {
    fn report(&self, _: &str, _: &str, _: f64) {}
}

fn executor(worker: FakeWorker, serving: Arc<FakeServing>) -> JobExecutor {
    JobExecutor::new(
        Arc::new(worker),
        serving,
        Arc::new(FakeTables),
        std::env::temp_dir(),
    )
}

fn no_cancel() -> CancelSignal {
    tokio::sync::watch::channel(false).1
}

#[tokio::test]
async fn sql_summary_holds_counts_only() {
    let ex = executor(FakeWorker::default(), Arc::default());
    let out = ex
        .execute(&claimed("a", JobKind::Sql), no_cancel(), &NoProgress)
        .await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("{out:?}")
    };
    assert_eq!(summary["row_counts"], serde_json::json!([3]));
}

#[tokio::test]
async fn sql_errors_name_the_category_and_retry_only_transient_ones() {
    let failed = FakeWorker {
        fail: Some(WorkerErrorKind::Failed),
    };
    let out = executor(failed, Arc::default())
        .execute(&claimed("a", JobKind::Sql), no_cancel(), &NoProgress)
        .await;
    assert_eq!(out, JobOutcome::failed("Failed: Conversion Error", false));
    let conflict = FakeWorker {
        fail: Some(WorkerErrorKind::CommitConflict),
    };
    let out = executor(conflict, Arc::default())
        .execute(&claimed("a", JobKind::Sql), no_cancel(), &NoProgress)
        .await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: true,
            ..
        }
    ));
    let cancelled = FakeWorker {
        fail: Some(WorkerErrorKind::Cancelled),
    };
    let out = executor(cancelled, Arc::default())
        .execute(&claimed("a", JobKind::Sql), no_cancel(), &NoProgress)
        .await;
    assert_eq!(out, JobOutcome::Cancelled);
}

#[tokio::test]
async fn serve_copy_loads_the_snapshot_with_its_source_in_the_comment() {
    let serving = Arc::new(FakeServing::default());
    let ex = executor(FakeWorker::default(), serving.clone());
    let out = ex
        .execute(&claimed("a", JobKind::ServeCopy), no_cancel(), &NoProgress)
        .await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    let loads = serving.loads.lock().unwrap();
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0].table, "orders_daily");
    assert_eq!(loads[0].columns[0].clickhouse_type, "Nullable(Int32)");
    let comment: serde_json::Value = serde_json::from_str(&loads[0].comment).unwrap();
    assert_eq!(
        comment,
        serde_json::json!({"source_table_id": "table-1", "snapshot_id": 42})
    );
    assert_eq!(serving.workspaces.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn serve_copy_refuses_unsafe_names() {
    let mut job = claimed("a", JobKind::ServeCopy);
    if let Some(copy) = job.spec.serve_copy.as_mut() {
        copy.target_table = "x; DROP TABLE y".into();
    }
    let out = executor(FakeWorker::default(), Arc::default())
        .execute(&job, no_cancel(), &NoProgress)
        .await;
    assert!(matches!(
        out,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
}
