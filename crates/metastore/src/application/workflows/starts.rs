//! Starting one task (business-spec workflows rules 2 and 8). A start
//! either produces its work or says why the task cannot start (a task
//! failure, retried like any other); the outer error is infrastructure.
//!
//! - sql: a `sql` job owned by the workflow's owner, run as the run-as,
//!   with the run's parameters bound as literals, in the run's transaction.
//! - mart_refresh, synced_table_refresh, change_feed_refresh: the refresh
//!   operation called as the run-as principal (its own checks and
//!   transaction); the job it queues is attached afterwards.
//! - run_workflow: a child run, when the run-as may run the child.
//!
//! Every task job also gets `workflow:<id> workflow job:<id>`, so the
//! workflow's ACL reaches it (workspace_objects workflow notes).

use std::collections::BTreeMap;

use serde_json::json;
use uuid::Uuid;

use super::WorkflowService;
use super::triggers::new_run;
use crate::application::Core;
use crate::application::jobs::{DEFAULT_MAX_ATTEMPTS, record};
use crate::domain::JobKind;
use crate::domain::workflow::run::MAX_DEPTH;
use crate::domain::workflow::{ParentLink, RunState, TaskKind, WorkflowRun, WorkflowTask, params};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, Tenant, TupleOp};
use lake_kernel::ports::Consistency;

/// A task start: its work, or why it could not start.
pub(super) type StartResult<T> = AppResult<Result<T, String>>;

/// The tuple that lets the workflow's ACL reach one of its task jobs.
pub(super) fn job_link(workflow: Uuid, job: Uuid) -> TupleOp {
    TupleOp::Write(RelationTuple::new(
        object(AuthzKind::Workflow, workflow),
        "workflow",
        object(AuthzKind::Job, job),
    ))
}

/// Whether `principal`, acting from the run's workspace, holds `relation`
/// on an object. The scheduler acts for the run-as here, outside any request.
async fn holds(
    core: &Core,
    tenant: Tenant,
    principal: &str,
    (relation, kind, id): (&str, AuthzKind, Uuid),
) -> AppResult<bool> {
    let tuple = RelationTuple::new(user(principal), relation, object(kind, id));
    let context = [RelationTuple::caller(principal, tenant.workspace_id)];
    let held = core
        .deps
        .authorizer
        .explain(
            tenant.account_id,
            &[tuple],
            &context,
            Consistency::HigherConsistency,
        )
        .await?;
    Ok(held.first() == Some(&true))
}

fn tenant_of(item_tenant: Tenant, run: &WorkflowRun) -> Tenant {
    Tenant {
        account_id: item_tenant.account_id,
        workspace_id: run.workspace_id,
    }
}

/// Queue the sql job of `task` in the run's transaction.
pub(super) async fn sql(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    (tenant, run): (Tenant, &WorkflowRun),
    task: &WorkflowTask,
) -> StartResult<Uuid> {
    let statement = task.sql.as_deref().unwrap_or_default();
    let bound = match params::bind(statement, &run.settings.parameters, &run.parameters) {
        Ok(sql) => sql,
        Err(e) => return Ok(Err(e.to_string())),
    };
    let on = match task.compute_id {
        Some(id) => match compute_for(core, uow, (tenant, run), id).await? {
            Ok(c) => Some(c),
            Err(why) => return Ok(Err(why)),
        },
        None => None,
    };
    // Only what a sql job carries (JobPayload); the task run links the job.
    let payload = json!({
        "catalog": task.catalog.clone().unwrap_or_default(),
        "sql": bound,
    });
    let owner = Principal::new(run.owner.clone(), tenant_of(tenant, run), false);
    let new = (JobKind::Sql, payload, DEFAULT_MAX_ATTEMPTS);
    let job = match record(core, uow, &owner, Some(&run.run_as), new).await {
        Ok(job) => job,
        Err(AppError::InvalidParameter(why)) => return Ok(Err(why)),
        Err(e) => return Err(e),
    };
    crate::application::compute::place_job(core, uow, owner.tenant, job.id, on).await?;
    uow.outbox()
        .enqueue(&[job_link(run.workflow_id, job.id)])
        .await?;
    Ok(Ok(job.id))
}

/// The compute a task names, when the run-as may use it.
async fn compute_for(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    (tenant, run): (Tenant, &WorkflowRun),
    id: Uuid,
) -> StartResult<crate::domain::compute::Compute> {
    let compute = match crate::application::compute::load(uow, &id.to_string()).await {
        Ok(c) => c,
        Err(AppError::NotFound(..)) => return Ok(Err(format!("compute {id} does not exist"))),
        Err(e) => return Err(e),
    };
    let relation = crate::domain::compute::ComputeLevel::CanUse.check_relation();
    let tenant = tenant_of(tenant, run);
    if !holds(
        core,
        tenant,
        &run.run_as,
        (&relation, AuthzKind::Compute, id),
    )
    .await?
    {
        return Ok(Err(format!(
            "{} does not have CAN_USE on compute {id}",
            run.run_as
        )));
    }
    Ok(Ok(compute))
}

/// Start a child run of the task's target workflow in the run's transaction.
pub(super) async fn child(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    (tenant, run): (Tenant, &WorkflowRun),
    task: &WorkflowTask,
) -> StartResult<Uuid> {
    let Some(target) = task.target_id else {
        return Ok(Err("run_workflow names no workflow".into()));
    };
    if run.depth + 1 > MAX_DEPTH {
        return Ok(Err(format!(
            "run_workflow nests deeper than {MAX_DEPTH} levels"
        )));
    }
    let Some(wf) = uow.workflows().lock(target).await? else {
        return Ok(Err(format!("workflow {target} does not exist")));
    };
    let tenant = tenant_of(tenant, run);
    if !holds(
        core,
        tenant,
        &run.run_as,
        ("can_manage_run", AuthzKind::Workflow, target),
    )
    .await?
    {
        return Ok(Err(format!(
            "{} does not have CAN_MANAGE_RUN on workflow {target}",
            run.run_as
        )));
    }
    let values = match params::resolve(&wf.settings.parameters, &BTreeMap::new()) {
        Ok(v) => v,
        Err(e) => return Ok(Err(format!("workflow {target}: {e}"))),
    };
    let link = ParentLink {
        run_id: run.id,
        task_key: task.key.clone(),
    };
    let child = new_run(
        core,
        uow,
        &wf,
        (run.trigger, values),
        Some((link, run.depth + 1)),
    )
    .await?;
    if child.state == RunState::Skipped {
        return Ok(Err(format!(
            "workflow {target} is at max_concurrent_runs; its run {} was skipped",
            child.id
        )));
    }
    Ok(Ok(child.id))
}

impl WorkflowService {
    /// Call the refresh operation of a mart, synced table or change feed
    /// as the run-as principal; returns the job it queued.
    pub(super) async fn refresh(
        &self,
        tenant: Tenant,
        run: &WorkflowRun,
        task: &WorkflowTask,
    ) -> StartResult<Uuid> {
        let Some(target) = task.target_id.map(|t| t.to_string()) else {
            return Ok(Err(format!(
                "a {} task names no target",
                task.kind.as_str()
            )));
        };
        let p = Principal::new(run.run_as.clone(), tenant_of(tenant, run), false);
        let queued = match task.kind {
            TaskKind::MartRefresh => self
                .serving
                .refresh_mart(&p, &target)
                .await
                .map(|m| m.last_job_id),
            TaskKind::SyncedTableRefresh => self
                .oltp
                .refresh_synced(&p, &target)
                .await
                .map(|s| s.last_job_id),
            TaskKind::ChangeFeedRefresh => self
                .oltp
                .refresh_feed(&p, &target)
                .await
                .map(|f| f.last_job_id),
            other => return Ok(Err(format!("{} is not a refresh task", other.as_str()))),
        };
        match queued {
            Ok(job) => Ok(Ok(job)),
            Err(e @ (AppError::Internal(_) | AppError::Unavailable(_))) => Err(e),
            Err(e) => Ok(Err(e.to_string())),
        }
    }
}
