//! Workflow runs as the API sees them: start a manual run, list and read
//! runs, cancel one, repair one (business-spec workflows rules 5-7).

use std::collections::BTreeMap;

use chrono::DateTime;
use uuid::Uuid;

use super::triggers::new_run;
use super::{WorkflowService, engine, load};
use crate::domain::workflow::{RunKey, RunState, TriggerKind, Workflow, WorkflowRun, params};
use crate::ports::UnitOfWork;
use crate::ports::workflows::RunQuery;
use lake_kernel::application::{AppError, AppResult, Missing, PageRequest};
use lake_kernel::domain::{AuthzKind, Principal};

/// Server maximum page size of listWorkflowRuns.
pub const MAX_RUNS: usize = 100;
const DEFAULT_RUNS: usize = 25;

/// listWorkflowRuns: an optional state and the page.
#[derive(Clone, Debug, Default)]
pub struct ListRuns {
    pub state: Option<String>,
    pub page: PageRequest,
}

fn bad_token() -> AppError {
    AppError::invalid("INVALID_PARAMETER_VALUE: page_token is not one this listing returned")
}

/// A page token: the last run's creation time (µs) and id.
fn encode(k: RunKey) -> String {
    format!("{}:{}", k.created_at.timestamp_micros(), k.id)
}

fn decode(raw: &str) -> AppResult<RunKey> {
    let (micros, id) = raw.split_once(':').ok_or_else(bad_token)?;
    let micros: i64 = micros.parse().map_err(|_| bad_token())?;
    Ok(RunKey {
        created_at: DateTime::from_timestamp_micros(micros).ok_or_else(bad_token)?,
        id: Uuid::parse_str(id).map_err(|_| bad_token())?,
    })
}

fn page_size(max_results: Option<i64>) -> AppResult<usize> {
    match max_results {
        None => Ok(DEFAULT_RUNS),
        Some(n) if (1..=MAX_RUNS as i64).contains(&n) => {
            Ok(usize::try_from(n).unwrap_or(DEFAULT_RUNS))
        }
        Some(_) => Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: max_results must be between 1 and {MAX_RUNS}"
        ))),
    }
}

fn run_missing(id: &str) -> AppError {
    AppError::not_found(Missing::WorkflowRun, id)
}

/// Run `run_id` of workflow `wf`, optionally locked (waiting for the engine).
async fn run_of(
    uow: &mut dyn UnitOfWork,
    wf: &Workflow,
    run_id: &str,
    lock: bool,
) -> AppResult<WorkflowRun> {
    let id = Uuid::parse_str(run_id).map_err(|_| run_missing(run_id))?;
    let run = if lock {
        uow.workflows().lock_run(id, false).await?
    } else {
        uow.workflows().run(id).await?
    };
    run.filter(|r| r.workflow_id == wf.id)
        .ok_or_else(|| run_missing(run_id))
}

impl WorkflowService {
    /// A manual run with parameter overrides; recorded as skipped past
    /// max_concurrent_runs.
    pub async fn run(
        &self,
        p: &Principal,
        id: &str,
        overrides: BTreeMap<String, String>,
    ) -> AppResult<WorkflowRun> {
        let g = self.core.guard("runWorkflow", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_MANAGE_RUN", AuthzKind::Workflow, wf.id)
            .await?;
        let values = params::resolve(&wf.settings.parameters, &overrides)?;
        // The row lock serialises starts, so max_concurrent_runs holds.
        let wf = uow
            .workflows()
            .lock(wf.id)
            .await?
            .ok_or_else(|| super::missing(id))?;
        let run = new_run(
            &self.core,
            uow.as_mut(),
            &wf,
            (TriggerKind::Manual, values),
            None,
        )
        .await?;
        self.core.commit(uow, p.tenant).await?;
        self.core.wake_workflows();
        Ok(run)
    }

    /// Runs of a workflow, newest first.
    pub async fn list_runs(
        &self,
        p: &Principal,
        id: &str,
        req: ListRuns,
    ) -> AppResult<(Vec<WorkflowRun>, Option<String>)> {
        let g = self.core.guard("listWorkflowRuns", p).await?;
        let state = req.state.as_deref().map(RunState::parse).transpose()?;
        let size = page_size(req.page.max_results)?;
        let after = req
            .page
            .page_token
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(decode)
            .transpose()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_VIEW", AuthzKind::Workflow, wf.id)
            .await?;
        let q = RunQuery {
            state,
            after,
            limit: size + 1,
        };
        let mut runs = uow.workflows().runs(wf.id, &q).await?;
        let next = if runs.len() > size {
            runs.truncate(size);
            runs.last().map(|r| encode(r.key()))
        } else {
            None
        };
        Ok((runs, next))
    }

    pub async fn get_run(&self, p: &Principal, id: &str, run_id: &str) -> AppResult<WorkflowRun> {
        let g = self.core.guard("getWorkflowRun", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_VIEW", AuthzKind::Workflow, wf.id)
            .await?;
        run_of(uow.as_mut(), &wf, run_id, false).await
    }

    /// Cancels queued and running tasks (their jobs and child runs too);
    /// a finished run is returned as it is.
    pub async fn cancel_run(
        &self,
        p: &Principal,
        id: &str,
        run_id: &str,
    ) -> AppResult<WorkflowRun> {
        let g = self.core.guard("cancelWorkflowRun", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_MANAGE_RUN", AuthzKind::Workflow, wf.id)
            .await?;
        let run = run_of(uow.as_mut(), &wf, run_id, true).await?;
        engine::cancel_tree(uow.as_mut(), run.id, self.core.now()).await?;
        let run = run_of(uow.as_mut(), &wf, run_id, false).await?;
        self.core.commit(uow, p.tenant).await?;
        self.core.wake_workflows();
        Ok(run)
    }

    /// Re-runs the selected (default: failed and cancelled) tasks and their
    /// downstream as a new attempt of the same run, with its parameters and
    /// settings. An active run is FAILED_PRECONDITION.
    pub async fn repair_run(
        &self,
        p: &Principal,
        id: &str,
        run_id: &str,
        tasks: Vec<String>,
    ) -> AppResult<WorkflowRun> {
        let g = self.core.guard("repairWorkflowRun", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_MANAGE_RUN", AuthzKind::Workflow, wf.id)
            .await?;
        let mut run = run_of(uow.as_mut(), &wf, run_id, true).await?;
        if !run.state.is_terminal() {
            return Err(AppError::FailedPrecondition(
                "FAILED_PRECONDITION: the run is still active; cancel it or wait for it to end"
                    .into(),
            ));
        }
        run.repair(&tasks)?;
        uow.workflows().save_run(&run).await?;
        self.core.commit(uow, p.tenant).await?;
        self.core.wake_workflows();
        Ok(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_tokens_round_trip_and_reject_garbage() {
        let k = RunKey {
            created_at: DateTime::from_timestamp_micros(1_765_000_000_123_456).unwrap(),
            id: Uuid::nil(),
        };
        assert_eq!(decode(&encode(k)).unwrap(), k);
        assert!(decode("nope").is_err());
        assert!(decode("12:not-a-uuid").is_err());
        assert_eq!(page_size(None).unwrap(), 25);
        assert!(page_size(Some(0)).is_err());
        assert!(page_size(Some(101)).is_err());
    }
}
