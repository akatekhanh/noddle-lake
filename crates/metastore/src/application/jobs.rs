//! Jobs (business-spec state_machine, workspace_objects ACLs). Submitting only
//! records a pending row (P-PLANE-01); a data-plane agent claims it over its
//! outbound stream (application::scheduler).

use std::sync::Arc;

use serde_json::Value;
use uuid::Uuid;

use super::{Core, compute};
use crate::domain::{AclLevel, Held, Job, JobKey, JobKind, JobQuery, JobStatus, JobView, NewJob};
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::PageRequest;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AuthzKind, Grant, PermissionsChange, Principal, PrivilegeAssignment, RelationTuple, TupleOp,
};

#[derive(Clone, Debug)]
pub struct SubmitJob {
    pub kind: String,
    pub max_attempts: Option<i32>,
    pub payload: Value,
}

pub const DEFAULT_MAX_ATTEMPTS: i32 = 3;

/// Server maximum page size of listJobs (payloads can carry SQL text).
pub const MAX_JOBS: usize = 100;

/// listJobs: an optional state and the page.
#[derive(Clone, Debug, Default)]
pub struct ListJobs {
    pub state: Option<String>,
    pub page: PageRequest,
}

#[derive(Clone)]
pub struct JobService {
    core: Arc<Core>,
}

/// Record a pending job in `uow` owned by (and running as) the caller.
pub(super) async fn enqueue(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    new: (JobKind, Value, i32),
) -> AppResult<Job> {
    enqueue_as(core, uow, p, None, new).await
}

/// Like `enqueue`, but the job runs as `run_as` when given: a synced table or
/// change feed refreshed by another CAN_MANAGE holder still acts as its
/// creator (business-spec oltp). The caller owns the job either way; it
/// runs on the workspace's default compute.
pub(super) async fn enqueue_as(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    run_as: Option<&str>,
    new: (JobKind, Value, i32),
) -> AppResult<Job> {
    let job = record(core, uow, p, run_as, new).await?;
    compute::place_job(core, uow, p.tenant, job.id, None).await?;
    Ok(job)
}

/// Insert the job row and its owner and workspace tuples.
pub(super) async fn record(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    run_as: Option<&str>,
    new: (JobKind, Value, i32),
) -> AppResult<Job> {
    let (kind, payload, max_attempts) = new;
    let mut job = Job::submit(
        NewJob {
            id: core.new_id(),
            workspace_id: p.tenant.workspace_id,
            kind,
            owner: p.name.clone(),
            payload,
            max_attempts,
        },
        core.now(),
    )?;
    if let Some(run_as) = run_as {
        job.run_as = run_as.to_string();
    }
    uow.jobs().insert(&job).await?;
    // The workspace link lets its WORKSPACE_ADMIN manage the job (authz/model.fga).
    uow.outbox()
        .enqueue(&[
            TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::Job, job.id)),
            TupleOp::Write(RelationTuple::workspace(
                AuthzKind::Job,
                job.id,
                job.workspace_id,
            )),
        ])
        .await?;
    Ok(job)
}

impl JobService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        JobService { core }
    }

    /// The submitter owns the job, so its level is IS_OWNER. Internal kinds
    /// are refused: only the service owning their record queues them.
    pub async fn submit(&self, p: &Principal, req: SubmitJob) -> AppResult<JobView> {
        self.submit_on(p, req, None).await
    }

    /// submitJob on a named compute (CAN_USE on it, a managed DuckDB job
    /// pool), or on the workspace's default compute when None.
    pub async fn submit_on(
        &self,
        p: &Principal,
        req: SubmitJob,
        compute_id: Option<&str>,
    ) -> AppResult<JobView> {
        let g = self.core.guard("submitJob", p).await?;
        g.authenticated()?;
        let kind = JobKind::parse(&req.kind)?;
        if kind.is_internal() {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: {} jobs are queued by the service that owns their record, not by submitJob",
                kind.as_str()
            )));
        }
        let attempts = req.max_attempts.unwrap_or(DEFAULT_MAX_ATTEMPTS);
        let mut uow = self.core.begin(p.tenant).await?;
        let on = match compute_id {
            Some(id) => Some(compute::usable_for_jobs(&g, uow.as_mut(), id).await?),
            None => None,
        };
        // stream_ingest: a KAFKA connection the caller may USE (ADR-031).
        let payload = if kind == JobKind::StreamIngest {
            super::stream::checked_payload(&g, uow.as_mut(), &req.payload).await?
        } else {
            req.payload
        };
        let new = (kind, payload, attempts);
        let job = record(&self.core, uow.as_mut(), p, None, new).await?;
        compute::place_job(&self.core, uow.as_mut(), p.tenant, job.id, on).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(JobView {
            job,
            caller_level: Some(AclLevel::IsOwner),
        })
    }

    /// Jobs of the calling workspace the caller may view, newest first:
    /// search-then-BatchCheck (R-09), never ListObjects. A WORKSPACE_ADMIN
    /// sees every job of the workspace because the model gives it CAN_MANAGE
    /// on each, so CAN_VIEW alone decides.
    pub async fn list(
        &self,
        p: &Principal,
        req: ListJobs,
    ) -> AppResult<(Vec<JobView>, Option<String>)> {
        let g = self.core.guard("listJobs", p).await?;
        let status = match req.state.as_deref().filter(|s| !s.is_empty()) {
            Some(raw) => Some(JobStatus::parse(raw)?),
            None => None,
        };
        let ws = p.tenant.workspace_id;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut cur = PageCursor::new(
            req.page.page_token.as_deref(),
            req.page.max_results,
            MAX_JOBS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let after = cur.after().map(JobKey::decode).transpose()?;
            let q = JobQuery {
                status,
                after,
                limit: n,
            };
            let batch = uow.jobs().list(ws, &q).await?;
            let ids: Vec<Uuid> = batch.iter().map(|j| j.id).collect();
            let view = g
                .filter("filter job CAN_VIEW", AuthzKind::Job, &ids)
                .await?;
            let shown = view.clone();
            let rows: Vec<(Job, bool)> = batch.into_iter().zip(view).collect();
            cur.absorb(rows, shown, n, |(j, _)| JobKey::of(j).encode());
        }
        let (rows, next) = cur.finish();
        Ok((with_levels(&g, rows).await?, next))
    }

    async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Job> {
        let uuid = Uuid::parse_str(id).map_err(|_| AppError::not_found(Missing::Job, id))?;
        uow.jobs()
            .get(uuid)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Job, id))
    }

    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<JobView> {
        let g = self.core.guard("getJob", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_VIEW", AuthzKind::Job, job.id)
            .await?;
        view_of(&g, job).await
    }

    pub async fn cancel(&self, p: &Principal, id: &str) -> AppResult<JobView> {
        let g = self.core.guard("cancelJob", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_MANAGE_RUN", AuthzKind::Job, job.id)
            .await?;
        job.cancel(self.core.now())?;
        uow.jobs().update(&job).await?;
        uow.commit().await?;
        self.core.wake_workflows();
        view_of(&g, job).await
    }

    pub async fn get_permissions(
        &self,
        p: &Principal,
        id: &str,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("getJobPermissions", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_MANAGE", AuthzKind::Job, job.id)
            .await?;
        acl(uow.as_mut(), &job).await
    }

    pub async fn update_permissions(
        &self,
        p: &Principal,
        id: &str,
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("updateJobPermissions", p).await?;
        let mut parsed = Vec::with_capacity(changes.len());
        for c in &changes {
            parsed.push(crate::domain::acl_change(&c.principal, &c.add, &c.remove)?);
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_MANAGE", AuthzKind::Job, job.id)
            .await?;
        let ops = acl_changes(uow.as_mut(), job.id, &parsed).await?;
        uow.outbox().enqueue(&ops).await?;
        let result = acl(uow.as_mut(), &job).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(result)
    }
}

/// One job the caller passed a CAN_VIEW (or stronger) check on.
async fn view_of(g: &Guard<'_>, job: Job) -> AppResult<JobView> {
    let mut views = with_levels(g, vec![(job, true)]).await?;
    views
        .pop()
        .ok_or_else(|| AppError::internal("job view lost its job"))
}

/// Attach the caller's level to each (job, holds CAN_VIEW) row. The levels
/// above CAN_VIEW are asked of the authorizer, so group grants count; they
/// describe the job and decide nothing (Guard::explain).
async fn with_levels(g: &Guard<'_>, rows: Vec<(Job, bool)>) -> AppResult<Vec<JobView>> {
    const ASKED: [AclLevel; 2] = [AclLevel::CanManage, AclLevel::CanManageRun];
    let p = g.principal();
    let questions: Vec<Question> = rows
        .iter()
        .flat_map(|(job, _)| {
            ASKED.map(|level| Question::new(level.check_relation(), AuthzKind::Job, job.id))
        })
        .collect();
    let answers = g.explain(&p.name, &questions).await?;
    if answers.len() != questions.len() {
        return Err(AppError::internal("authorizer answered a different count"));
    }
    let views = rows
        .into_iter()
        .zip(answers.chunks(ASKED.len()))
        .map(|((job, view), a)| {
            let held = Held {
                owner: job.owner == p.name,
                manage: a.first().copied().unwrap_or(false),
                manage_run: a.get(1).copied().unwrap_or(false),
                view,
            };
            JobView {
                caller_level: held.highest(),
                job,
            }
        })
        .collect();
    Ok(views)
}

/// Record ACL rows and return the tuple operations they derive; a revoke
/// deletes the tuple of the subject its row stored.
async fn acl_changes(
    uow: &mut dyn UnitOfWork,
    job: Uuid,
    parsed: &[PermissionsChange<AclLevel>],
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Job, job);
    let mut ops = Vec::new();
    for c in parsed {
        for level in &c.remove {
            let Some(stored) = uow.jobs().acl_remove(job, &c.principal, *level).await? else {
                continue;
            };
            let subject = subjects::of_row(uow, &c.principal, stored).await?;
            let t = RelationTuple::new(subject, level.grant_relation()?, on.clone());
            ops.push(TupleOp::Delete(t));
        }
        if c.add.is_empty() {
            continue;
        }
        let subject = subjects::subject(uow, &c.principal).await?;
        for level in &c.add {
            if uow
                .jobs()
                .acl_add(job, &c.principal, *level, &subject)
                .await?
            {
                let t = RelationTuple::new(subject.clone(), level.grant_relation()?, on.clone());
                ops.push(TupleOp::Write(t));
            }
        }
    }
    Ok(ops)
}

/// The job's ACL as assignments, the owner shown as IS_OWNER.
async fn acl(uow: &mut dyn UnitOfWork, job: &Job) -> AppResult<Vec<PrivilegeAssignment>> {
    let mut rows = uow.jobs().acl(job.id).await?;
    rows.push((job.owner.clone(), AclLevel::IsOwner));
    let grants = rows.into_iter().map(|(principal, level)| Grant {
        principal,
        privilege: level.name().to_string(),
    });
    Ok(lake_kernel::domain::acl::assignments(grants))
}
