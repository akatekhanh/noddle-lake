//! Jobs (business-spec state_machine, workspace_objects ACLs). Submitting only
//! records a pending row (P-PLANE-01); a data-plane agent claims it over its
//! outbound stream (application::scheduler).

use std::sync::Arc;

use serde_json::Value;
use uuid::Uuid;

use super::permissions::RawChange;
use super::{AppError, AppResult, Core, Missing, subjects};
use crate::domain::tuple::object;
use crate::domain::{
    AclLevel, AuthzKind, Grant, Job, JobKind, NewJob, PermissionsChange, Principal,
    PrivilegeAssignment, RelationTuple, TupleOp,
};
use crate::ports::UnitOfWork;

#[derive(Clone, Debug)]
pub struct SubmitJob {
    pub kind: String,
    pub max_attempts: Option<i32>,
    pub payload: Value,
}

pub const DEFAULT_MAX_ATTEMPTS: i32 = 3;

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
/// creator (business-spec oltp). The caller owns the job either way.
pub(super) async fn enqueue_as(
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
    uow.outbox()
        .enqueue(&[TupleOp::Write(RelationTuple::owner(
            &p.name,
            AuthzKind::Job,
            job.id,
        ))])
        .await?;
    Ok(job)
}

impl JobService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        JobService { core }
    }

    pub async fn submit(&self, p: &Principal, req: SubmitJob) -> AppResult<Job> {
        self.core.guard("submitJob", p).await?.authenticated()?;
        let kind = JobKind::parse(&req.kind)?;
        let attempts = req.max_attempts.unwrap_or(DEFAULT_MAX_ATTEMPTS);
        let mut uow = self.core.begin(p.tenant).await?;
        let job = enqueue(&self.core, uow.as_mut(), p, (kind, req.payload, attempts)).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(job)
    }

    async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Job> {
        let uuid = Uuid::parse_str(id).map_err(|_| AppError::not_found(Missing::Job, id))?;
        uow.jobs()
            .get(uuid)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Job, id))
    }

    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<Job> {
        let g = self.core.guard("getJob", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_VIEW", AuthzKind::Job, job.id)
            .await?;
        Ok(job)
    }

    pub async fn cancel(&self, p: &Principal, id: &str) -> AppResult<Job> {
        let g = self.core.guard("cancelJob", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_MANAGE_RUN", AuthzKind::Job, job.id)
            .await?;
        job.cancel(self.core.now())?;
        uow.jobs().update(&job).await?;
        uow.commit().await?;
        Ok(job)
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
            parsed.push(PermissionsChange::parse_acl(
                &c.principal,
                &c.add,
                &c.remove,
            )?);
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

/// Record ACL rows and return the tuple operations they derive.
async fn acl_changes(
    uow: &mut dyn UnitOfWork,
    job: Uuid,
    parsed: &[PermissionsChange<AclLevel>],
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Job, job);
    let mut ops = Vec::new();
    for c in parsed {
        let subject = subjects::subject(uow, &c.principal).await?;
        for level in &c.remove {
            if uow.jobs().acl_remove(job, &c.principal, *level).await? {
                let t = RelationTuple::new(subject.clone(), level.grant_relation()?, on.clone());
                ops.push(TupleOp::Delete(t));
            }
        }
        for level in &c.add {
            if uow.jobs().acl_add(job, &c.principal, *level).await? {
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
    Ok(crate::domain::privilege::assignments(grants))
}
