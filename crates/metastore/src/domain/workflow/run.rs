//! Workflow runs and their task runs (business-spec workflows rules 1, 5,
//! 6, 7). A run keeps a snapshot of the settings it started with, so an
//! edit never changes a run already started. The application observes each
//! running task's job (or child run), feeds the outcome in, and applies the
//! decisions; every rule about order, retries, timeouts, cancellation and
//! repair lives here.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

use super::dag;
use super::settings::{RunIf, TriggerKind, WorkflowSettings, WorkflowTask};

/// WorkflowRun.state and TaskRun.state (business-spec workflows.run_states).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Skipped,
}

impl RunState {
    pub const ALL: [RunState; 6] = [
        RunState::Queued,
        RunState::Running,
        RunState::Succeeded,
        RunState::Failed,
        RunState::Cancelled,
        RunState::Skipped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Queued => "queued",
            RunState::Running => "running",
            RunState::Succeeded => "succeeded",
            RunState::Failed => "failed",
            RunState::Cancelled => "cancelled",
            RunState::Skipped => "skipped",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        RunState::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| DomainError::Invalid(format!("unknown run state {raw:?}")))
    }

    pub fn is_terminal(self) -> bool {
        !matches!(self, RunState::Queued | RunState::Running)
    }
}

/// A running task whose job was never recorded (the process died while
/// starting it) is failed after this long.
pub const STARTING_GRACE_SECS: i64 = 300;
/// Most levels of run_workflow nesting.
pub const MAX_DEPTH: i32 = 5;

/// One task of one run. `attempt` counts the tries of the current run
/// attempt (it starts again at 0 when the run is repaired).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRun {
    pub task_key: String,
    pub state: RunState,
    pub attempt: i32,
    pub job_id: Option<Uuid>,
    pub child_run_id: Option<Uuid>,
    /// Queued for a retry no earlier than this.
    pub retry_at: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
}

impl TaskRun {
    fn queued(key: &str) -> Self {
        TaskRun {
            task_key: key.to_string(),
            state: RunState::Queued,
            attempt: 0,
            job_id: None,
            child_run_id: None,
            retry_at: None,
            started_at: None,
            ended_at: None,
            error: None,
        }
    }
}

/// The run_workflow task of a parent run that started this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParentLink {
    pub run_id: Uuid,
    pub task_key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkflowRun {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workspace_id: Uuid,
    pub state: RunState,
    pub trigger: TriggerKind,
    /// 1 + number of repairs.
    pub attempt: i32,
    pub parameters: BTreeMap<String, String>,
    pub run_as: String,
    /// The workflow's owner when the run started; owns the task jobs.
    pub owner: String,
    /// The settings the run started with.
    pub settings: WorkflowSettings,
    pub parent: Option<ParentLink>,
    pub depth: i32,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub tasks: Vec<TaskRun>,
}

/// Listing position of runs: newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunKey {
    pub created_at: DateTime<Utc>,
    pub id: Uuid,
}

/// What a new run is made of.
#[derive(Clone, Debug)]
pub struct NewRun {
    pub id: Uuid,
    pub workflow_id: Uuid,
    pub workspace_id: Uuid,
    pub trigger: TriggerKind,
    pub parameters: BTreeMap<String, String>,
    pub run_as: String,
    pub owner: String,
    pub settings: WorkflowSettings,
    pub parent: Option<ParentLink>,
    pub depth: i32,
}

/// How a running task's work ended, as the application observed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Failed(String),
    /// Its job or child run was cancelled by someone else.
    Cancelled(String),
    /// It ran past timeout_seconds; its work has been cancelled.
    TimedOut,
}

/// What the application should do next with a queued task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Start(String),
    Skip(String),
}

/// What a start produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    Job(Uuid),
    Child(Uuid),
    /// Being started outside the run's transaction; the job comes later.
    Pending,
}

/// Work to stop when a run is cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Job(Uuid),
    Child(Uuid),
}

impl WorkflowRun {
    /// A queued run, or a skipped one when `active` runs of the workflow
    /// already reach max_concurrent_runs (rule 5).
    pub fn new(new: NewRun, active: usize, now: DateTime<Utc>) -> Self {
        let limit = usize::try_from(new.settings.max_concurrent_runs).unwrap_or(1);
        let skipped = active >= limit;
        let tasks = if skipped {
            vec![]
        } else {
            new.settings
                .tasks
                .iter()
                .map(|t| TaskRun::queued(&t.key))
                .collect()
        };
        WorkflowRun {
            id: new.id,
            workflow_id: new.workflow_id,
            workspace_id: new.workspace_id,
            state: if skipped {
                RunState::Skipped
            } else {
                RunState::Queued
            },
            trigger: new.trigger,
            attempt: 1,
            parameters: new.parameters,
            run_as: new.run_as,
            owner: new.owner,
            settings: new.settings,
            parent: new.parent,
            depth: new.depth,
            created_at: now,
            started_at: None,
            ended_at: skipped.then_some(now),
            tasks,
        }
    }

    pub fn key(&self) -> RunKey {
        RunKey {
            created_at: self.created_at,
            id: self.id,
        }
    }

    pub fn task_run(&self, key: &str) -> Option<&TaskRun> {
        self.tasks.iter().find(|t| t.task_key == key)
    }

    fn task_run_mut(&mut self, key: &str) -> Option<&mut TaskRun> {
        self.tasks.iter_mut().find(|t| t.task_key == key)
    }

    fn state_of(&self, key: &str) -> Option<RunState> {
        self.task_run(key).map(|t| t.state)
    }

    /// Tasks that are running (their job or child run is to be observed).
    pub fn running(&self) -> Vec<TaskRun> {
        self.tasks
            .iter()
            .filter(|t| t.state == RunState::Running)
            .cloned()
            .collect()
    }

    /// Queued tasks whose dependencies are all done: start the ones whose
    /// run_if holds, skip the others (rule 1). Tasks waiting for a retry
    /// delay or for a dependency are left alone.
    pub fn decisions(&self, now: DateTime<Utc>) -> Vec<Decision> {
        if self.state.is_terminal() {
            return vec![];
        }
        let mut out = Vec::new();
        for task in &self.settings.tasks {
            let Some(run) = self.task_run(&task.key) else {
                continue;
            };
            if run.state != RunState::Queued || run.retry_at.is_some_and(|t| t > now) {
                continue;
            }
            if let Some(start) = self.ready(task) {
                out.push(if start {
                    Decision::Start(task.key.clone())
                } else {
                    Decision::Skip(task.key.clone())
                });
            }
        }
        out
    }

    /// None while a dependency is unfinished; otherwise whether run_if holds.
    fn ready(&self, task: &WorkflowTask) -> Option<bool> {
        let mut states = Vec::with_capacity(task.depends_on.len());
        for dep in &task.depends_on {
            let s = self.state_of(dep)?;
            if !s.is_terminal() {
                return None;
            }
            states.push(s);
        }
        Some(match task.run_if {
            RunIf::AllSucceeded => states.iter().all(|s| *s == RunState::Succeeded),
            RunIf::AllDone => true,
            RunIf::AtLeastOneFailed => states.contains(&RunState::Failed),
        })
    }

    /// The task started (or is being started): a new try.
    pub fn mark_started(&mut self, key: &str, started: Started, now: DateTime<Utc>) {
        if let Some(t) = self.task_run_mut(key) {
            t.state = RunState::Running;
            t.attempt += 1;
            t.retry_at = None;
            t.started_at = Some(now);
            t.ended_at = None;
            (t.job_id, t.child_run_id) = match started {
                Started::Job(id) => (Some(id), None),
                Started::Child(id) => (None, Some(id)),
                Started::Pending => (None, None),
            };
        }
        if self.state == RunState::Queued {
            self.state = RunState::Running;
            self.started_at.get_or_insert(now);
        }
    }

    /// The job a pending start produced.
    pub fn attach_job(&mut self, key: &str, job: Uuid) {
        if let Some(t) = self.task_run_mut(key)
            && t.state == RunState::Running
        {
            t.job_id = Some(job);
        }
    }

    /// A task whose dependencies did not satisfy its run_if.
    pub fn skip(&mut self, key: &str, now: DateTime<Utc>) {
        if let Some(t) = self.task_run_mut(key) {
            t.state = RunState::Skipped;
            t.ended_at = Some(now);
            t.error = Some("skipped: its dependencies did not satisfy run_if".into());
        }
    }

    /// Whether a running task has run past its timeout.
    pub fn timed_out(&self, key: &str, now: DateTime<Utc>) -> bool {
        let (Some(task), Some(run)) = (self.settings.task(key), self.task_run(key)) else {
            return false;
        };
        task.timeout_seconds > 0
            && run.state == RunState::Running
            && run
                .started_at
                .is_some_and(|s| now - s >= Duration::seconds(task.timeout_seconds))
    }

    /// Whether a running task never got its job recorded.
    pub fn lost(&self, key: &str, now: DateTime<Utc>) -> bool {
        self.task_run(key).is_some_and(|t| {
            t.state == RunState::Running
                && t.job_id.is_none()
                && t.child_run_id.is_none()
                && t.started_at
                    .is_some_and(|s| now - s >= Duration::seconds(STARTING_GRACE_SECS))
        })
    }

    /// Apply how a running task ended. A failure (a timeout included) with
    /// retries left queues it again after its retry delay (rule 6).
    pub fn observe(&mut self, key: &str, outcome: Outcome, now: DateTime<Utc>) {
        let retry = self
            .settings
            .task(key)
            .map(|t| (t.max_retries, t.retry_delay_seconds, t.timeout_seconds));
        let Some(t) = self.task_run_mut(key) else {
            return;
        };
        let (max_retries, delay, timeout) = retry.unwrap_or((0, 0, 0));
        let error = match outcome {
            Outcome::Succeeded => {
                t.state = RunState::Succeeded;
                t.ended_at = Some(now);
                t.error = None;
                return;
            }
            Outcome::Cancelled(why) => {
                t.state = RunState::Cancelled;
                t.ended_at = Some(now);
                t.error = Some(why);
                return;
            }
            Outcome::Failed(why) => why,
            Outcome::TimedOut => format!("timed out after {timeout} s"),
        };
        t.error = Some(error);
        if i64::from(t.attempt) <= max_retries {
            t.state = RunState::Queued;
            t.retry_at = Some(now + Duration::seconds(delay));
            t.job_id = None;
            t.child_run_id = None;
        } else {
            t.state = RunState::Failed;
            t.ended_at = Some(now);
        }
    }

    /// Once every task is done, the run takes its final state: failed when
    /// a task failed, else cancelled when one was cancelled, else succeeded.
    pub fn finish_if_done(&mut self, now: DateTime<Utc>) -> bool {
        if self.state.is_terminal() || !self.tasks.iter().all(|t| t.state.is_terminal()) {
            return false;
        }
        let has = |s: RunState| self.tasks.iter().any(|t| t.state == s);
        self.state = if has(RunState::Failed) {
            RunState::Failed
        } else if has(RunState::Cancelled) {
            RunState::Cancelled
        } else {
            RunState::Succeeded
        };
        self.ended_at = Some(now);
        true
    }

    /// Cancel queued and running tasks; downstream tasks never start. The
    /// returned work must be stopped. A finished run is left as it is.
    pub fn cancel(&mut self, now: DateTime<Utc>) -> Vec<Stop> {
        if self.state.is_terminal() {
            return vec![];
        }
        let mut stops = Vec::new();
        for t in &mut self.tasks {
            if t.state.is_terminal() {
                continue;
            }
            if let Some(job) = t.job_id.filter(|_| t.state == RunState::Running) {
                stops.push(Stop::Job(job));
            }
            if let Some(child) = t.child_run_id.filter(|_| t.state == RunState::Running) {
                stops.push(Stop::Child(child));
            }
            t.state = RunState::Cancelled;
            t.ended_at = Some(now);
            t.error
                .get_or_insert_with(|| "cancelled with its run".into());
        }
        self.state = RunState::Cancelled;
        self.ended_at = Some(now);
        stops
    }

    /// Re-run `selection` (default: every failed or cancelled task) and
    /// everything downstream of it, as attempt + 1 of this run (rule 7).
    /// Returns the task keys that will run again.
    pub fn repair(&mut self, selection: &[String]) -> Result<BTreeSet<String>, DomainError> {
        if !self.state.is_terminal() {
            return Err(DomainError::Invalid(
                "the run is still active; cancel it or wait".into(),
            ));
        }
        if self.state == RunState::Skipped {
            return Err(DomainError::Invalid(
                "a skipped run never ran; start a new run".into(),
            ));
        }
        let roots: BTreeSet<String> = if selection.is_empty() {
            self.tasks
                .iter()
                .filter(|t| matches!(t.state, RunState::Failed | RunState::Cancelled))
                .map(|t| t.task_key.clone())
                .collect()
        } else {
            for key in selection {
                if self.task_run(key).is_none() {
                    return Err(DomainError::Invalid(format!("the run has no task {key}")));
                }
            }
            selection.iter().cloned().collect()
        };
        if roots.is_empty() {
            return Err(DomainError::Invalid(
                "the run has no failed or cancelled task to repair".into(),
            ));
        }
        let rerun = dag::downstream(&self.settings.tasks, &roots);
        for t in &mut self.tasks {
            if rerun.contains(&t.task_key) {
                *t = TaskRun::queued(&t.task_key);
            }
        }
        self.attempt += 1;
        self.state = RunState::Queued;
        self.ended_at = None;
        Ok(rerun)
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
