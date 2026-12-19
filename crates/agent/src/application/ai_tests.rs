//! Batch inference in sql jobs (phase 14, P14c; AC-AI14-05): a job with AI
//! access runs its worker with it, every count the worker reports goes out
//! as progress at once, and the last counts land in the completion summary.

use super::executor::JobExecutor;
use super::tests::{FakeServing, no_cancel, spec};
use crate::domain::ai::{AiAccess, AiUsage};
use crate::domain::job::{CatalogToken, ClaimedJob, JobKind, JobOutcome};
use crate::ports::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

fn usage(rows: u64, failed_rows: u64) -> AiUsage {
    AiUsage {
        rows,
        failed_rows,
        calls: 1,
        tokens: 18,
    }
}

/// Reports two counts through the AI run, then ends as told.
struct AiWorker {
    fail: bool,
    seen_token: Mutex<Option<String>>,
}

#[async_trait::async_trait]
impl Worker for AiWorker {
    async fn run_sql(&self, _: &SqlRun, _: CancelSignal) -> Result<SqlReport, WorkerError> {
        Ok(SqlReport {
            attempts: 1,
            row_counts: vec![0],
        })
    }
    async fn run_sql_ai(
        &self,
        _: &SqlRun,
        ai: &AiRun,
        _: CancelSignal,
    ) -> Result<SqlReport, WorkerError> {
        *self.seen_token.lock().unwrap() = Some(ai.access.expose_token().to_string());
        ai.events.send(usage(2, 0)).unwrap();
        tokio::task::yield_now().await;
        ai.events.send(usage(3, 1)).unwrap();
        if self.fail {
            return Err(WorkerError {
                kind: WorkerErrorKind::Failed,
                category: "Invalid Input Error".into(),
            });
        }
        Ok(SqlReport {
            attempts: 1,
            row_counts: vec![0],
        })
    }
    async fn export(&self, _: &ExportRun, _: CancelSignal) -> Result<ExportReport, WorkerError> {
        unreachable!("sql jobs only")
    }
    async fn describe(&self, _: &DescribeRun, _: CancelSignal) -> Result<TargetState, WorkerError> {
        unreachable!("sql jobs only")
    }
    async fn discard(&self, _: &Path) {}
}

struct Tables;

#[async_trait::async_trait]
impl TableDirectory for Tables {
    async fn table_id(&self, _: &str, _: &CatalogToken) -> Result<String, DirectoryError> {
        Ok("t".into())
    }
}

#[derive(Default)]
struct Counts(Mutex<Vec<AiUsage>>);

impl ProgressSink for Counts {
    fn report(&self, _: &str, _: &str, _: f64) {}
    fn ai_usage(&self, _: &str, usage: AiUsage) {
        self.0.lock().unwrap().push(usage);
    }
}

fn batch_job(ai: bool) -> ClaimedJob {
    let mut spec = spec(JobKind::Sql);
    spec.sql = "CREATE TABLE lake.s1.out AS SELECT ai_query('chat', body, '{\"fail_on_error\": false}') AS r FROM lake.s1.docs".into();
    spec.ai = ai.then(|| AiAccess::new("tok-run-as", r#"{"chat_endpoint":"chat"}"#));
    ClaimedJob {
        job_id: "j1".into(),
        attempt: 1,
        spec,
    }
}

async fn run(fail: bool, ai: bool) -> (JobOutcome, Vec<AiUsage>, Option<String>) {
    let worker = Arc::new(AiWorker {
        fail,
        seen_token: Mutex::new(None),
    });
    let ex = JobExecutor::new(
        worker.clone(),
        Arc::new(FakeServing::default()),
        Arc::new(Tables),
        std::env::temp_dir(),
    );
    let progress = Counts::default();
    let outcome = ex.execute(&batch_job(ai), no_cancel(), &progress).await;
    let seen = worker.seen_token.lock().unwrap().clone();
    let counts = progress.0.lock().unwrap().clone();
    (outcome, counts, seen)
}

// covers("AC-AI14-05")
#[tokio::test]
async fn a_batch_job_reports_its_ai_counts_while_it_runs_and_at_the_end() {
    let (outcome, counts, token) = run(false, true).await;
    assert_eq!(token.as_deref(), Some("tok-run-as"), "the run-as token");
    assert_eq!(
        counts,
        vec![usage(2, 0), usage(3, 1)],
        "rows done and failed"
    );
    let JobOutcome::Succeeded { summary } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(summary["ai"]["rows"], 3);
    assert_eq!(summary["ai"]["failed_rows"], 1);
    assert_eq!(summary["ai"]["tokens"], 18);
}

#[tokio::test]
async fn a_failed_batch_job_still_reports_its_counts_and_a_plain_job_none() {
    let (outcome, counts, _) = run(true, true).await;
    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    assert_eq!(counts.last(), Some(&usage(3, 1)));

    let (outcome, counts, token) = run(false, false).await;
    assert!(token.is_none() && counts.is_empty());
    let JobOutcome::Succeeded { summary } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(summary.get("ai").is_none());
}
