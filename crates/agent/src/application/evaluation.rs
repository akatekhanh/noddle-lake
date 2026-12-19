//! An evaluation job (phase 17, business-spec ai.evaluation): the worker
//! runs the spec (JobSpec.sql) with the job's AI access - reading the
//! dataset through the catalog as the run-as principal, scoring through
//! the AI gateway as that principal, writing the result table - and the
//! job's summary is its counts (M1).

use serde_json::Value;
use tokio::sync::mpsc;

use super::executor::{StepFailure, fatal};
use crate::domain::job::ClaimedJob;
use crate::ports::{AiRun, CancelSignal, SqlRun, Worker};

/// Run the evaluation; its summary, or why it failed.
pub(super) async fn run(
    worker: &dyn Worker,
    job: &ClaimedJob,
    work_dir: &std::path::Path,
    cancel: CancelSignal,
) -> Result<Value, StepFailure> {
    let Some(access) = &job.spec.ai else {
        return Err(fatal(
            "an evaluation job needs AI access (the account has no ai product)",
        ));
    };
    if job.spec.sql.trim().is_empty() {
        return Err(fatal("an evaluation job carries no spec"));
    }
    let run = SqlRun {
        catalog: job.spec.catalog.clone(),
        statements: vec![job.spec.sql.clone()],
        transaction: false,
        token: job.spec.catalog_token.clone(),
        work_dir: work_dir.to_path_buf(),
        limits: job.spec.limits(),
    };
    // Scoring calls are counted by the gateway's own usage, not as AI
    // function progress: the events channel is drained and dropped.
    let (events, _rx) = mpsc::unbounded_channel();
    let ai = AiRun {
        access: access.clone(),
        events,
    };
    Ok(worker.run_evaluation(&run, &ai, cancel).await?)
}
