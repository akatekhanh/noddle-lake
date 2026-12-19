//! The `evaluation` job (phase 17, business-spec ai.evaluation): at claim
//! time its spec is rebuilt from the run record in the job's workspace -
//! dataset and result tables, endpoints, scorers, row cap and the dataset's
//! evaluation columns now - never from the stored payload, which only names
//! the run. The spec travels as JSON in agent.proto JobSpec.sql (as
//! vector_sync did before it had a message); the scheduler adds JobSpec.ai,
//! the run-as principal's data token for the AI gateway (job_access).

use serde_json::json;

use crate::application::oltp::claims::{InternalSpec, Rebuilt};
use crate::domain::ai::evaluation::dataset_columns;
use crate::domain::{Job, JobKind};
use crate::ports::UnitOfWork;
use lake_kernel::application::AppResult;
use lake_kernel::domain::principal::principal_id;

/// What the worker's evaluation module reads (LAKE_EVALUATION_SPEC).
pub const SPEC_VERSION: u32 = 1;

/// The spec of an evaluation job, or why it can never run.
pub async fn rebuild(uow: &mut dyn UnitOfWork, job: &Job) -> AppResult<Rebuilt> {
    let refused = |why: &str| Ok(Rebuilt::Refused(why.to_string()));
    if job.kind != JobKind::Evaluation {
        return refused("not an evaluation job");
    }
    let Some(run) = uow.evaluations().run_of_job(job.id).await? else {
        return refused("the evaluation run or its dataset was deleted");
    };
    let Some(table) = uow.tables().table_by_id(run.dataset_table_id).await? else {
        return refused("the evaluation dataset's table was dropped");
    };
    let columns = match dataset_columns(table.metadata.as_ref()) {
        Ok(c) => c,
        Err(e) => return refused(&e.to_string()),
    };
    // The AI gateway resolves the job's data token to this name.
    uow.principals()
        .record(principal_id(&job.run_as), &job.run_as)
        .await?;
    let spec = json!({
        "version": SPEC_VERSION,
        "run_id": run.id,
        "dataset_table": table.full_name(),
        "results_table": run.results_table,
        "columns": columns,
        "candidate_endpoint": run.candidate_endpoint,
        "judge_endpoint": run.judge_endpoint,
        "scorers": run.scorers,
        "max_rows": run.max_rows,
    });
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        catalog: table.catalog_name.clone(),
        evaluation: Some(spec.to_string()),
        ..InternalSpec::default()
    })))
}
