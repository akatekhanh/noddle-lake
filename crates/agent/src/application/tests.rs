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

pub(super) fn spec(kind: JobKind) -> JobSpec {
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
        system_export: None,
        compute: None,
        vector_sync: None,
        stream_ingest: None,
        workspace_purge: None,
        ai: None,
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

fn running(d: &mut Dispatcher, id: &str) {
    d.on_message(offer(id));
    d.on_message(Inbound::ClaimResult {
        job_id: id.into(),
        granted: true,
        job: Some(Box::new(claimed(id, JobKind::Sql))),
    });
}

fn renewed(ids: &[&str]) -> Inbound {
    Inbound::LeaseRenewed {
        job_ids: ids.iter().map(|s| s.to_string()).collect(),
    }
}

fn succeeded() -> JobOutcome {
    JobOutcome::Succeeded {
        summary: serde_json::json!({}),
    }
}

#[test]
fn a_job_left_out_of_lease_renewed_is_stopped_and_never_reported() {
    let mut d = Dispatcher::new(3, "t");
    d.hello();
    running(&mut d, "a");
    running(&mut d, "b");
    d.heartbeat();
    // Claimed after the heartbeat went out: not in its answer, not lost.
    running(&mut d, "c");
    let actions = d.on_message(renewed(&["a"]));
    assert_eq!(actions, vec![Action::LeaseLost("b".into())]);
    // A lost job is not renewed again, still takes its slot, and its
    // result (even a success) is never sent: no second completion.
    let Outbound::Heartbeat {
        running_job_ids,
        free_slots,
    } = d.heartbeat()
    else {
        panic!("heartbeat")
    };
    assert_eq!(running_job_ids, vec!["a".to_string(), "c".to_string()]);
    assert_eq!(free_slots, 0);
    assert!(d.on_message(offer("b")).is_empty(), "still winding down");
    assert_eq!(d.on_finished("b", succeeded()), None);
    assert!(matches!(
        d.on_finished("a", succeeded()),
        Some(Outbound::Complete { .. })
    ));
    assert_eq!(d.free_slots(), 2);
}

#[test]
fn lease_answers_without_a_heartbeat_or_after_a_new_session_change_nothing() {
    let mut d = Dispatcher::new(2, "t");
    d.hello();
    running(&mut d, "a");
    assert!(d.on_message(renewed(&[])).is_empty(), "nothing was asked");
    d.heartbeat();
    // The stream died before the answer; the new session forgets the ask.
    d.hello();
    assert!(d.on_message(renewed(&[])).is_empty());
    assert!(matches!(
        d.on_finished("a", succeeded()),
        Some(Outbound::Complete { .. })
    ));
}

#[test]
fn a_refused_agent_abandons_every_running_job_silently() {
    let mut d = Dispatcher::new(3, "t");
    d.hello();
    running(&mut d, "a");
    running(&mut d, "b");
    d.on_message(offer("c"));
    let mut abandoned = d.abandon_all();
    abandoned.sort();
    assert_eq!(abandoned, vec!["a".to_string(), "b".to_string()]);
    assert!(d.abandon_all().is_empty(), "already abandoned");
    assert_eq!(d.on_finished("a", succeeded()), None);
    let failed = JobOutcome::Failed {
        error: "x".into(),
        retryable: true,
    };
    assert_eq!(d.on_finished("b", failed), None);
    assert_eq!(d.free_slots(), 3, "the claim in flight is forgotten too");
}

#[test]
fn results_carry_the_claims_attempt() {
    let mut d = Dispatcher::new(2, "t");
    d.hello();
    for (id, attempt) in [("a", 3), ("b", 2)] {
        d.on_message(offer(id));
        let mut job = claimed(id, JobKind::Sql);
        job.attempt = attempt;
        d.on_message(Inbound::ClaimResult {
            job_id: id.into(),
            granted: true,
            job: Some(Box::new(job)),
        });
    }
    assert!(d.reports("a"));
    assert_eq!(
        d.on_finished("a", succeeded()),
        Some(Outbound::Complete {
            job_id: "a".into(),
            attempt: 3,
            result_json: "{}".into(),
        })
    );
    let failed = JobOutcome::Failed {
        error: "x".into(),
        retryable: true,
    };
    assert!(matches!(
        d.on_finished("b", failed),
        Some(Outbound::Fail { attempt: 2, .. })
    ));
    assert!(!d.reports("a"), "finished jobs report nothing more");
}

#[derive(Default)]
pub(super) struct FakeWorker {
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
pub(super) struct FakeServing {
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

pub(super) struct NoProgress;

impl ProgressSink for NoProgress {
    fn report(&self, _: &str, _: &str, _: f64) {}
}

pub(super) fn executor(worker: FakeWorker, serving: Arc<FakeServing>) -> JobExecutor {
    JobExecutor::new(
        Arc::new(worker),
        serving,
        Arc::new(FakeTables),
        std::env::temp_dir(),
    )
}

pub(super) fn no_cancel() -> CancelSignal {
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
    // A commit DuckDB could not complete (TransactionContext Error) uses the
    // job's remaining attempts instead of failing it at attempt 1.
    let transient = FakeWorker {
        fail: Some(WorkerErrorKind::Transient),
    };
    let out = executor(transient, Arc::default())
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
