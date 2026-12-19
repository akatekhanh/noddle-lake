//! A sql job that calls AI functions (phase 14, P14c - batch inference):
//! the worker runs with the job's AI access, and every count it reports
//! while it runs goes out as JobProgress.ai at once. The last counts are
//! returned for the job's CompleteJob summary. Counts only (M1).

use crate::domain::ai::{AiAccess, AiUsage};
use crate::ports::{AiRun, CancelSignal, ProgressSink, SqlReport, SqlRun, Worker, WorkerError};
use tokio::sync::mpsc;

/// Runs `run` with AI access, forwarding the worker's counts to `progress`
/// as they arrive; returns the run's result and the last counts seen.
pub(super) async fn run(
    worker: &dyn Worker,
    (job_id, run, access): (&str, &SqlRun, &AiAccess),
    cancel: CancelSignal,
    progress: &dyn ProgressSink,
) -> (Result<SqlReport, WorkerError>, Option<AiUsage>) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let ai = AiRun {
        access: access.clone(),
        events: tx,
    };
    let mut last = None;
    let result = {
        let work = worker.run_sql_ai(run, &ai, cancel);
        tokio::pin!(work);
        loop {
            tokio::select! {
                result = &mut work => break result,
                Some(usage) = rx.recv() => {
                    last = Some(usage);
                    progress.ai_usage(job_id, usage);
                }
            }
        }
    };
    // Counts sent in the same instant the worker ended.
    while let Ok(usage) = rx.try_recv() {
        last = Some(usage);
        progress.ai_usage(job_id, usage);
    }
    (result, last)
}
