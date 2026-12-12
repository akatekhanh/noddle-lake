//! Workflow ports: the tenant-scoped repository (part of the unit of work)
//! and the scheduler's cross-tenant view of what is due, plus the timezone
//! database cron triggers are evaluated in.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::AclLevel;
use crate::domain::workflow::{
    RunKey, RunState, Schedule, Workflow, WorkflowKey, WorkflowRun, ZoneRules,
};
use lake_kernel::application::AppResult;
use lake_kernel::domain::{DomainError, Tenant};
use lake_kernel::ports::StoredSubject;

/// listWorkflowRuns: an optional state, newest first after `after`.
#[derive(Clone, Copy, Debug, Default)]
pub struct RunQuery {
    pub state: Option<RunState>,
    pub after: Option<RunKey>,
    pub limit: usize,
}

/// Workflows of the calling workspace and their ACL, schedules and runs.
#[async_trait]
pub trait WorkflowRepository: Send {
    async fn insert(&mut self, w: &Workflow) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Workflow>>;
    /// The workflow row locked for this transaction (run starts serialise on it).
    async fn lock(&mut self, id: Uuid) -> AppResult<Option<Workflow>>;
    /// Workflows by (name, id), strictly after `after`.
    async fn list(&mut self, after: Option<&WorkflowKey>, limit: usize)
    -> AppResult<Vec<Workflow>>;
    async fn update(&mut self, w: &Workflow) -> AppResult<()>;
    /// Deletes the workflow with its ACL rows, schedule and runs.
    async fn delete(&mut self, id: Uuid) -> AppResult<()>;
    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, AclLevel)>>;
    /// Returns true when the row is new; `subject` is its tuple's subject.
    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: AclLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn acl_remove(
        &mut self,
        id: Uuid,
        principal: &str,
        level: AclLevel,
    ) -> AppResult<Option<StoredSubject>>;
    async fn schedule(&mut self, id: Uuid) -> AppResult<Option<Schedule>>;
    /// The schedule row locked, or None when absent or another scheduler holds it.
    async fn lock_schedule(&mut self, id: Uuid) -> AppResult<Option<Schedule>>;
    /// Insert or replace the schedule of `s.workflow_id`.
    async fn save_schedule(&mut self, s: &Schedule) -> AppResult<()>;
    async fn delete_schedule(&mut self, id: Uuid) -> AppResult<()>;
    /// Insert a run with its task runs.
    async fn insert_run(&mut self, r: &WorkflowRun) -> AppResult<()>;
    async fn run(&mut self, id: Uuid) -> AppResult<Option<WorkflowRun>>;
    /// The run locked for this transaction, or None when absent. With
    /// `skip_locked`, also None while another transaction holds it.
    async fn lock_run(&mut self, id: Uuid, skip_locked: bool) -> AppResult<Option<WorkflowRun>>;
    /// Write the run's state and every task run.
    async fn save_run(&mut self, r: &WorkflowRun) -> AppResult<()>;
    async fn runs(&mut self, workflow: Uuid, q: &RunQuery) -> AppResult<Vec<WorkflowRun>>;
    /// The newest run of each workflow listed that has one.
    async fn last_runs(&mut self, workflows: &[Uuid]) -> AppResult<Vec<WorkflowRun>>;
    /// Ids of the workflow's queued and running runs.
    async fn active_runs(&mut self, workflow: Uuid) -> AppResult<Vec<Uuid>>;
}

/// Something of one tenant the scheduler must look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkItem {
    pub tenant: Tenant,
    pub workflow_id: Uuid,
    pub run_id: Option<Uuid>,
}

/// The scheduler's cross-tenant view (role lake_scheduler): only ids and
/// tenants; every change is made in the tenant's own unit of work.
#[async_trait]
pub trait WorkflowSchedule: Send + Sync {
    /// Schedules of unpaused workflows to look at now: cron ones whose slot
    /// has come, and every table_update one.
    async fn due(&self, now: DateTime<Utc>, limit: usize) -> AppResult<Vec<WorkItem>>;
    /// Queued and running runs, oldest first.
    async fn active_runs(&self, limit: usize) -> AppResult<Vec<WorkItem>>;
    /// The run whose task ran this job (repaired-away jobs included), if any.
    async fn run_of_job(&self, job: Uuid) -> AppResult<Option<WorkItem>>;
}

/// The timezone database (IANA names).
pub trait TimeZones: Send + Sync {
    /// The rules of a named zone, or INVALID_PARAMETER_VALUE for an unknown name.
    fn zone(&self, name: &str) -> Result<Arc<dyn ZoneRules>, DomainError>;
}
