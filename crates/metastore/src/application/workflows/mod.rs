//! Workflows (business-spec workflows, workspace_objects workflow): CRUD and
//! pause here; ACLs in `acl`; runs as the API sees them in `runs`; the
//! scheduler's side - triggers and the run engine that turns ready tasks
//! into jobs - in `triggers`, `engine` and `starts`.
//!
//! Every task runs as the workflow's run-as principal: a sql task is a job
//! whose run_as it is, a mart or OLTP refresh is the refresh operation
//! called as that principal (so its checks are made against it), and a
//! run_workflow task starts a child run the run-as may run.

mod acl;
mod engine;
mod runs;
mod starts;
mod triggers;

use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::oltp::OltpService;
use super::serving::ServingService;
use super::{Core, compute};
use crate::domain::AclLevel;
use crate::domain::compute::{ComputeKind, ComputeLevel, Engine};
use crate::domain::workflow::{
    RawSettings, TaskKind, TriggerKind, Workflow, WorkflowKey, WorkflowRun, WorkflowSettings,
};
use crate::ports::UnitOfWork;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing, PageRequest};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

pub use acl::level_of;
pub use runs::{ListRuns, MAX_RUNS};

/// Server maximum page size of listWorkflows.
pub const MAX_WORKFLOWS: usize = 200;

/// A workflow as its readers see it.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkflowView {
    pub workflow: Workflow,
    /// The caller's level (workspace admins hold CAN_MANAGE on every workflow).
    pub caller_level: Option<AclLevel>,
    /// The next cron slot; None for other triggers and while paused.
    pub next_run_at: Option<DateTime<Utc>>,
    /// The newest run (listWorkflows only).
    pub last_run: Option<WorkflowRun>,
}

#[derive(Clone)]
pub struct WorkflowService {
    core: Arc<Core>,
    serving: ServingService,
    oltp: OltpService,
}

/// A compute a task names: a managed DuckDB job pool `run_as` may use.
async fn compute_usable(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    run_as: &str,
    id: Uuid,
) -> AppResult<()> {
    let c = compute::load(uow, &id.to_string()).await?;
    let q = Question::new(
        ComputeLevel::CanUse.check_relation(),
        AuthzKind::Compute,
        c.id,
    );
    if g.explain(run_as, &[q]).await?.first() != Some(&true) {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {run_as} does not have CAN_USE on compute {id}"
        )));
    }
    if !c.is_managed() || c.kind != ComputeKind::JobPool || c.engine != Engine::Duckdb {
        return Err(AppError::invalid(
            "INVALID_PARAMETER_VALUE: tasks run on managed DuckDB job pools only",
        ));
    }
    Ok(())
}

fn missing(id: &str) -> AppError {
    AppError::not_found(Missing::Workflow, id)
}

/// The workflow `id` of the calling workspace.
async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Workflow> {
    let uuid = Uuid::parse_str(id).map_err(|_| missing(id))?;
    uow.workflows().get(uuid).await?.ok_or_else(|| missing(id))
}

/// run_as on create: the caller unless named; another principal needs the
/// identity role check (identity_objects.rules[1], identity::check_run_as).
fn run_as_on_create(p: &Principal, requested: Option<&str>) -> String {
    match requested.map(str::trim).filter(|r| !r.is_empty()) {
        None => p.name.clone(),
        Some(r) => r.to_string(),
    }
}

/// run_as on update: unchanged, or changed by IS_OWNER (to another
/// principal under identity::check_run_as).
fn run_as_on_update(p: &Principal, wf: &Workflow, requested: Option<&str>) -> AppResult<String> {
    let Some(r) = requested
        .map(str::trim)
        .filter(|r| !r.is_empty() && *r != wf.run_as)
    else {
        return Ok(wf.run_as.clone());
    };
    if wf.owner != p.name {
        return Err(AppError::PermissionDenied(
            "PERMISSION_DENIED: only the workflow's owner (IS_OWNER) changes run_as.".into(),
        ));
    }
    Ok(r.to_string())
}

impl WorkflowService {
    pub(super) fn new(core: Arc<Core>, serving: ServingService, oltp: OltpService) -> Self {
        WorkflowService {
            core,
            serving,
            oltp,
        }
    }

    /// Settings that are valid on their own and in the workspace: a known
    /// timezone, run_workflow targets that are other workflows of the
    /// workspace, computes the run-as may use for jobs.
    async fn check_settings(
        &self,
        g: &Guard<'_>,
        uow: &mut dyn UnitOfWork,
        (settings, run_as, own_id): (&WorkflowSettings, &str, Option<Uuid>),
    ) -> AppResult<()> {
        if settings.trigger.kind == TriggerKind::Cron {
            self.core.deps.zones.zone(&settings.trigger.timezone)?;
        }
        for t in &settings.tasks {
            if let (TaskKind::RunWorkflow, Some(target)) = (t.kind, t.target_id)
                && (Some(target) == own_id || uow.workflows().get(target).await?.is_none())
            {
                return Err(AppError::invalid(format!(
                    "INVALID_PARAMETER_VALUE: task {}: workflow {target} is not another workflow of this workspace",
                    t.key
                )));
            }
            if let Some(compute) = t.compute_id {
                compute_usable(g, uow, run_as, compute).await?;
            }
        }
        Ok(())
    }

    /// Workflows of the calling workspace the caller can view, by name.
    pub async fn list(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<(Vec<WorkflowView>, Option<String>)> {
        let g = self.core.guard("listWorkflows", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_WORKFLOWS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let after = cur.after().map(WorkflowKey::decode).transpose()?;
            let batch = uow.workflows().list(after.as_ref(), n).await?;
            let levels = acl::levels(&g, &batch).await?;
            let shown: Vec<bool> = levels.iter().map(|l| l.is_some()).collect();
            let rows: Vec<(Workflow, Option<AclLevel>)> = batch.into_iter().zip(levels).collect();
            cur.absorb(rows, shown, n, |(w, _)| WorkflowKey::of(w).encode());
        }
        let (rows, next) = cur.finish();
        let ids: Vec<Uuid> = rows.iter().map(|(w, _)| w.id).collect();
        let mut last = uow.workflows().last_runs(&ids).await?;
        let mut views = Vec::with_capacity(rows.len());
        for (workflow, caller_level) in rows {
            let next_run_at = triggers::next_run_at(uow.as_mut(), &workflow).await?;
            let pos = last.iter().position(|r| r.workflow_id == workflow.id);
            views.push(WorkflowView {
                last_run: pos.map(|i| last.swap_remove(i)),
                workflow,
                caller_level,
                next_run_at,
            });
        }
        Ok((views, next))
    }

    /// The caller becomes IS_OWNER and the run-as principal.
    pub async fn create(&self, p: &Principal, raw: RawSettings) -> AppResult<WorkflowView> {
        let g = self.core.guard("createWorkflow", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let run_as = run_as_on_create(p, raw.run_as.as_deref());
        let settings = raw.parse()?;
        let mut uow = self.core.begin(p.tenant).await?;
        super::identity::check_run_as(&g, uow.as_mut(), p, &run_as).await?;
        self.check_settings(&g, uow.as_mut(), (&settings, &run_as, None))
            .await?;
        let now = self.core.now();
        let wf = Workflow {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            owner: p.name.clone(),
            run_as,
            settings,
            paused: false,
            created_at: now,
            created_by: p.name.clone(),
            updated_at: now,
        };
        uow.workflows().insert(&wf).await?;
        triggers::arm(&self.core, uow.as_mut(), &wf, None).await?;
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::Workflow, wf.id)),
                TupleOp::Write(RelationTuple::workspace(
                    AuthzKind::Workflow,
                    wf.id,
                    wf.workspace_id,
                )),
            ])
            .await?;
        let next_run_at = triggers::next_run_at(uow.as_mut(), &wf).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(WorkflowView {
            workflow: wf,
            caller_level: Some(AclLevel::IsOwner),
            next_run_at,
            last_run: None,
        })
    }

    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<WorkflowView> {
        let g = self.core.guard("getWorkflow", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_VIEW", AuthzKind::Workflow, wf.id)
            .await?;
        self.view(&g, uow.as_mut(), wf).await
    }

    async fn view(
        &self,
        g: &Guard<'_>,
        uow: &mut dyn UnitOfWork,
        workflow: Workflow,
    ) -> AppResult<WorkflowView> {
        let caller_level = level_of(g, &workflow).await?;
        let next_run_at = triggers::next_run_at(uow, &workflow).await?;
        Ok(WorkflowView {
            workflow,
            caller_level,
            next_run_at,
            last_run: None,
        })
    }

    /// Replaces tasks, trigger, parameters and limits (CAN_MANAGE); run_as
    /// changes only by IS_OWNER. Runs already started keep their settings.
    pub async fn update(
        &self,
        p: &Principal,
        id: &str,
        raw: RawSettings,
    ) -> AppResult<WorkflowView> {
        let g = self.core.guard("updateWorkflow", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_MANAGE", AuthzKind::Workflow, wf.id)
            .await?;
        let run_as = run_as_on_update(p, &wf, raw.run_as.as_deref())?;
        if run_as != wf.run_as {
            super::identity::check_run_as(&g, uow.as_mut(), p, &run_as).await?;
        }
        let settings = raw.parse()?;
        self.check_settings(&g, uow.as_mut(), (&settings, &run_as, Some(wf.id)))
            .await?;
        let previous = wf.clone();
        wf.run_as = run_as;
        wf.settings = settings;
        wf.updated_at = self.core.now();
        uow.workflows().update(&wf).await?;
        triggers::arm(&self.core, uow.as_mut(), &wf, Some(&previous)).await?;
        let view = self.view(&g, uow.as_mut(), wf).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(view)
    }

    /// Deletes the workflow (IS_OWNER) and cancels its active runs; the
    /// jobs of its tasks stay, so run history stays in system.lakeflow.job_runs.
    pub async fn delete(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.core.guard("deleteWorkflow", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let wf = load(uow.as_mut(), id).await?;
        g.check("check workflow IS_OWNER", AuthzKind::Workflow, wf.id)
            .await?;
        let now = self.core.now();
        for run_id in uow.workflows().active_runs(wf.id).await? {
            engine::cancel_tree(uow.as_mut(), run_id, now).await?;
        }
        let mut ops = acl::revoke_all(uow.as_mut(), wf.id).await?;
        ops.push(TupleOp::Delete(RelationTuple::owner(
            &wf.owner,
            AuthzKind::Workflow,
            wf.id,
        )));
        ops.push(TupleOp::Delete(RelationTuple::workspace(
            AuthzKind::Workflow,
            wf.id,
            wf.workspace_id,
        )));
        uow.outbox().enqueue(&ops).await?;
        uow.workflows().delete(wf.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(())
    }

    /// Pause or resume the trigger (CAN_MANAGE). A resumed cron fires once
    /// for the slots it missed: its stored slot stayed where it was.
    pub async fn set_paused(
        &self,
        p: &Principal,
        id: &str,
        paused: bool,
    ) -> AppResult<WorkflowView> {
        let g = self.core.guard("setWorkflowPaused", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut wf = load(uow.as_mut(), id).await?;
        g.check("check workflow CAN_MANAGE", AuthzKind::Workflow, wf.id)
            .await?;
        if wf.paused != paused {
            wf.paused = paused;
            wf.updated_at = self.core.now();
            uow.workflows().update(&wf).await?;
        }
        let view = self.view(&g, uow.as_mut(), wf).await?;
        self.core.commit(uow, p.tenant).await?;
        self.core.wake_workflows();
        Ok(view)
    }
}
