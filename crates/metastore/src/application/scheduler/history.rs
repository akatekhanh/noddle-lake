//! Job statements in query history (business-spec insights.query_history,
//! AC-INS-01): when a sql job ends - an agent completed or finally failed
//! it, or its last lease ran out - the control plane keeps the M1 entry of
//! its statement (statement id = job id): who, which compute, the
//! statement's keyword, timings, rows, status and an error class, never the
//! text or the error message. The entry is the cue of the query.history
//! export (migration 0020), for which the data plane writes the full row,
//! text included, from the line its agent logged (P-BOUNDARY-01).
//!
//! The entry is recorded after the job's own transition commits: a failure
//! here is logged and never undoes or fails the job's result.

use serde_json::Value;
use uuid::Uuid;

use super::SchedulerService;
use crate::domain::insights::{
    JOB_FAILED, QueryHistoryEntry, SOURCE_JOB, SOURCE_WORKFLOW, job_error_class, statement_keyword,
};
use crate::domain::{Job, JobKind, JobStatus};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

/// Where a job statement ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobPlace {
    pub compute_id: Uuid,
    pub compute_name: String,
    /// A workflow task's job (source `workflow`), else `job`.
    pub workflow: bool,
}

/// The M1 entry of an ended sql job. The agent's summary may carry
/// `started_at` and `duration_ms` (epoch ms) and `row_counts`; without them
/// (a failed attempt reports only its error) the job's queue and finish
/// times stand in.
pub fn job_entry(job: &Job, place: JobPlace) -> QueryHistoryEntry {
    let result = job.result.as_ref();
    let number = |key: &str| result.and_then(|r| r.get(key)).and_then(Value::as_i64);
    let finished = job.finished_at.unwrap_or(job.created_at).timestamp_millis();
    let started = number("started_at").unwrap_or_else(|| job.created_at.timestamp_millis());
    let rows = result
        .and_then(|r| r.get("row_counts"))
        .and_then(Value::as_array)
        .map(|counts| counts.iter().filter_map(Value::as_i64).sum());
    let error_class = (job.status == JobStatus::Failed).then(|| {
        job.error
            .as_deref()
            .map_or_else(|| JOB_FAILED.to_string(), job_error_class)
    });
    let sql = job.payload.get("sql").and_then(Value::as_str).unwrap_or("");
    QueryHistoryEntry {
        statement_id: job.id,
        workspace_id: job.workspace_id,
        principal: job.run_as.clone(),
        compute_id: place.compute_id,
        compute_name: place.compute_name,
        source: if place.workflow {
            SOURCE_WORKFLOW
        } else {
            SOURCE_JOB
        }
        .to_string(),
        statement_kind: statement_keyword(sql),
        tables: vec![],
        status: job.status.as_str().to_string(),
        error_class,
        started_at: started.max(0),
        duration_ms: Some(number("duration_ms").unwrap_or((finished - started).max(0))),
        rows,
        bytes_read: None,
    }
}

impl SchedulerService {
    /// Record the history entry of `job` when it is a sql job that ended.
    pub(super) async fn record_statement(&self, job: &Job) {
        if job.kind != JobKind::Sql || !job.status.is_terminal() {
            return;
        }
        if let Err(e) = self.try_record_statement(job).await {
            tracing::warn!(job = %job.id, "a job statement's history entry was not recorded: {e}");
        }
    }

    /// A job queued before phase 6 has no compute; it gets no entry (every
    /// job since runs on a compute, the workspace's default at least).
    async fn try_record_statement(&self, job: &Job) -> AppResult<()> {
        let deps = &self.core.deps;
        let Some(placed) = deps.queue.placement(job.id).await? else {
            return Ok(());
        };
        let computes = deps.compute.placements(&[job.id]).await?;
        let Some(compute_id) = computes.first().map(|p| p.compute_id) else {
            return Ok(());
        };
        let workflow = deps.workflow_schedule.run_of_job(job.id).await?.is_some();
        let tenant = Tenant {
            account_id: placed.account_id,
            workspace_id: job.workspace_id,
        };
        let mut uow = self.core.begin(tenant).await?;
        let compute_name = uow
            .computes()
            .get(compute_id)
            .await?
            .map(|c| c.name)
            .unwrap_or_default();
        let place = JobPlace {
            compute_id,
            compute_name,
            workflow,
        };
        let entry = job_entry(job, place);
        entry.validate()?;
        uow.query_history().upsert(&[entry]).await?;
        self.core.commit(uow, tenant).await
    }
}
