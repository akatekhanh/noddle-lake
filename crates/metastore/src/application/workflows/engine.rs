//! The run engine (scheduler role). Each pass fires due triggers, then
//! advances every active run in its tenant's transaction, holding the run's
//! row lock (SKIP LOCKED: another scheduler process takes another run):
//! observe running tasks (job states, child runs, timeouts), apply the
//! run's decisions (start, skip), finish the run when every task is done.
//! A job that ends wakes the engine at once (SchedulerService).

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::WorkflowService;
use super::starts::{self, job_link};
use crate::domain::JobStatus;
use crate::domain::workflow::{
    Decision, Outcome, RunState, Started, Stop, TaskKind, TaskRun, WorkflowRun,
};
use crate::ports::UnitOfWork;
use crate::ports::workflows::WorkItem;
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

/// Most schedules and runs one pass looks at.
const BATCH: usize = 500;
/// Bound on decision rounds in one pass (each start or skip ends a round's
/// task; retries with no delay end when retries run out).
const MAX_ROUNDS: usize = 10_000;

/// What one engine pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub fired: usize,
    pub advanced: usize,
}

/// Cancel a queued or running job; a finished one is left as it is.
async fn cancel_job(uow: &mut dyn UnitOfWork, id: Uuid, now: DateTime<Utc>) -> AppResult<()> {
    if let Some(mut job) = uow.jobs().get(id).await?
        && !job.status.is_terminal()
    {
        job.cancel(now)?;
        uow.jobs().update(&job).await?;
    }
    Ok(())
}

/// Cancel a run, its running jobs and its child runs, recursively.
pub(super) async fn cancel_tree(
    uow: &mut dyn UnitOfWork,
    run_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let mut pending = vec![run_id];
    while let Some(id) = pending.pop() {
        let Some(mut run) = uow.workflows().run(id).await? else {
            continue;
        };
        for stop in run.cancel(now) {
            match stop {
                Stop::Job(job) => cancel_job(uow, job, now).await?,
                Stop::Child(child) => pending.push(child),
            }
        }
        uow.workflows().save_run(&run).await?;
    }
    Ok(())
}

/// How a running task's job ended, if it has.
fn job_outcome(status: JobStatus, error: Option<String>) -> Option<Outcome> {
    match status {
        JobStatus::Succeeded => Some(Outcome::Succeeded),
        JobStatus::Failed => Some(Outcome::Failed(
            error.unwrap_or_else(|| "its job failed".into()),
        )),
        JobStatus::Cancelled => Some(Outcome::Cancelled("its job was cancelled".into())),
        JobStatus::Pending | JobStatus::Running => None,
    }
}

/// How a run_workflow task's child run ended, if it has.
fn child_outcome(child: &WorkflowRun) -> Option<Outcome> {
    match child.state {
        RunState::Succeeded => Some(Outcome::Succeeded),
        RunState::Cancelled => Some(Outcome::Cancelled(format!(
            "child run {} was cancelled",
            child.id
        ))),
        RunState::Failed | RunState::Skipped => Some(Outcome::Failed(format!(
            "child run {} {}",
            child.id,
            child.state.as_str()
        ))),
        RunState::Queued | RunState::Running => None,
    }
}

/// Observe one running task; stops its work when it timed out.
async fn observe_task(
    uow: &mut dyn UnitOfWork,
    run: &WorkflowRun,
    task: &TaskRun,
    now: DateTime<Utc>,
) -> AppResult<Option<Outcome>> {
    let timed_out = run.timed_out(&task.task_key, now);
    if let Some(job_id) = task.job_id {
        let Some(job) = uow.jobs().get(job_id).await? else {
            return Ok(Some(Outcome::Failed(format!(
                "job {job_id} no longer exists"
            ))));
        };
        if let Some(o) = job_outcome(job.status, job.error) {
            return Ok(Some(o));
        }
        if timed_out {
            cancel_job(uow, job_id, now).await?;
            return Ok(Some(Outcome::TimedOut));
        }
        return Ok(None);
    }
    if let Some(child_id) = task.child_run_id {
        let Some(child) = uow.workflows().run(child_id).await? else {
            return Ok(Some(Outcome::Failed(format!(
                "child run {child_id} was deleted"
            ))));
        };
        if let Some(o) = child_outcome(&child) {
            return Ok(Some(o));
        }
        if timed_out {
            cancel_tree(uow, child_id, now).await?;
            return Ok(Some(Outcome::TimedOut));
        }
        return Ok(None);
    }
    Ok(run
        .lost(&task.task_key, now)
        .then(|| Outcome::Failed("the task's job was never recorded".into())))
}

async fn observe_running(
    uow: &mut dyn UnitOfWork,
    run: &mut WorkflowRun,
    now: DateTime<Utc>,
) -> AppResult<()> {
    for task in run.running() {
        if let Some(outcome) = observe_task(uow, run, &task, now).await? {
            run.observe(&task.task_key, outcome, now);
        }
    }
    Ok(())
}

impl WorkflowService {
    /// One scheduler pass: fire due triggers, then advance active runs.
    pub async fn tick(&self) -> AppResult<TickReport> {
        Ok(TickReport {
            fired: self.fire_due().await?,
            advanced: self.advance_active().await?,
        })
    }

    /// Fire every due trigger; one failing does not stop the others.
    async fn fire_due(&self) -> AppResult<usize> {
        let due = self
            .core
            .deps
            .workflow_schedule
            .due(self.core.now(), BATCH)
            .await?;
        let mut fired = 0;
        for item in due {
            match self.fire(item).await {
                Ok(f) => fired += usize::from(f),
                Err(e) => {
                    tracing::warn!(workflow = %item.workflow_id, error = %e, "workflow trigger failed")
                }
            }
        }
        Ok(fired)
    }

    /// Advance every active run; one failing does not stop the others.
    async fn advance_active(&self) -> AppResult<usize> {
        let active = self.core.deps.workflow_schedule.active_runs(BATCH).await?;
        let mut advanced = 0;
        for item in active {
            match self.advance(item).await {
                Ok(a) => advanced += usize::from(a),
                Err(e) => {
                    tracing::warn!(run = ?item.run_id, error = %e, "workflow run step failed")
                }
            }
        }
        Ok(advanced)
    }

    /// Resolves when a task job ended or a run was started, cancelled or
    /// repaired; the loop driving `tick` also wakes on its own interval.
    pub async fn woken(&self) {
        self.core.workflow_wake.notified().await;
    }

    /// Advance one run. Returns whether it was looked at (not locked elsewhere).
    async fn advance(&self, item: WorkItem) -> AppResult<bool> {
        let Some(run_id) = item.run_id else {
            return Ok(false);
        };
        let now = self.core.now();
        let mut uow = self.core.begin(item.tenant).await?;
        let Some(mut run) = uow.workflows().lock_run(run_id, true).await? else {
            return Ok(false);
        };
        if run.state.is_terminal() {
            return Ok(false);
        }
        observe_running(uow.as_mut(), &mut run, now).await?;
        let refreshes = self
            .decide(uow.as_mut(), item.tenant, &mut run, now)
            .await?;
        run.finish_if_done(now);
        uow.workflows().save_run(&run).await?;
        self.core.commit(uow, item.tenant).await?;
        for key in refreshes {
            self.start_refresh(item.tenant, &run, &key).await?;
        }
        Ok(true)
    }

    /// Apply the run's decisions until none are left. sql and run_workflow
    /// tasks start in this transaction; refresh tasks are marked started
    /// and returned, to be started once it commits.
    async fn decide(
        &self,
        uow: &mut dyn UnitOfWork,
        tenant: Tenant,
        run: &mut WorkflowRun,
        now: DateTime<Utc>,
    ) -> AppResult<Vec<String>> {
        let mut refreshes = Vec::new();
        for _ in 0..MAX_ROUNDS {
            let decisions = run.decisions(now);
            if decisions.is_empty() {
                break;
            }
            for decision in decisions {
                match decision {
                    Decision::Skip(key) => run.skip(&key, now),
                    Decision::Start(key) => {
                        if let Some(key) = self.start(uow, (tenant, now), run, key).await? {
                            refreshes.push(key);
                        }
                    }
                }
            }
        }
        Ok(refreshes)
    }

    /// Start one task; returns its key when it is a refresh to start later.
    async fn start(
        &self,
        uow: &mut dyn UnitOfWork,
        (tenant, now): (Tenant, DateTime<Utc>),
        run: &mut WorkflowRun,
        key: String,
    ) -> AppResult<Option<String>> {
        let Some(task) = run.settings.task(&key).cloned() else {
            run.skip(&key, now);
            return Ok(None);
        };
        let started = match task.kind {
            TaskKind::Sql => starts::sql(&self.core, uow, (tenant, run), &task)
                .await?
                .map(Started::Job),
            TaskKind::RunWorkflow => starts::child(&self.core, uow, (tenant, run), &task)
                .await?
                .map(Started::Child),
            _ => {
                run.mark_started(&key, Started::Pending, now);
                return Ok(Some(key));
            }
        };
        match started {
            Ok(s) => run.mark_started(&key, s, now),
            Err(why) => {
                run.mark_started(&key, Started::Pending, now);
                run.observe(&key, Outcome::Failed(why), now);
            }
        }
        Ok(None)
    }

    /// Call a refresh task's operation as the run-as, then record its job
    /// (or its failure) on the run.
    async fn start_refresh(&self, tenant: Tenant, run: &WorkflowRun, key: &str) -> AppResult<()> {
        let Some(task) = run.settings.task(key).cloned() else {
            return Ok(());
        };
        let result = self.refresh(tenant, run, &task).await?;
        let now = self.core.now();
        let mut uow = self.core.begin(tenant).await?;
        let Some(mut current) = uow.workflows().lock_run(run.id, false).await? else {
            return Ok(());
        };
        let still_starting = current
            .task_run(key)
            .is_some_and(|t| t.state == RunState::Running && t.job_id.is_none());
        match result {
            Ok(job) if still_starting => {
                current.attach_job(key, job);
                uow.outbox()
                    .enqueue(&[job_link(run.workflow_id, job)])
                    .await?;
            }
            // The run was cancelled meanwhile: stop the job it no longer wants.
            Ok(job) => cancel_job(uow.as_mut(), job, now).await?,
            Err(why) if still_starting => current.observe(key, Outcome::Failed(why), now),
            Err(_) => {}
        }
        uow.workflows().save_run(&current).await?;
        self.core.commit(uow, tenant).await?;
        Ok(())
    }
}
