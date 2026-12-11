//! Jobs (business-spec state_machine, workspace_objects ACLs). Submitting only
//! records a pending row (P-PLANE-01); data-plane agents claim it in phase 2.

use std::sync::Arc;

use serde_json::Value;
use uuid::Uuid;

use super::{AppError, AppResult, Core, Missing};
use crate::domain::tuple::object;
use crate::domain::{
    AclLevel, AuthzKind, Job, JobKind, PermissionsChange, Principal, PrivilegeAssignment,
    RelationTuple, TupleOp,
};
use crate::ports::UnitOfWork;

use super::permissions::RawChange;

#[derive(Clone, Debug)]
pub struct SubmitJob {
    pub kind: String,
    pub max_attempts: Option<i32>,
    pub payload: Value,
}

#[derive(Clone)]
pub struct JobService {
    core: Arc<Core>,
}

impl JobService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        JobService { core }
    }

    pub async fn submit(&self, p: &Principal, req: SubmitJob) -> AppResult<Job> {
        self.core.guard("submitJob", p)?.authenticated()?;
        let kind = JobKind::parse(&req.kind)?;
        let job = Job::submit(
            self.core.deps.ids.new_id(),
            p.tenant.workspace_id,
            kind,
            &p.name,
            req.payload,
            req.max_attempts.unwrap_or(3),
            self.core.deps.clock.now(),
        )?;
        let mut uow = self.core.begin(p.tenant).await?;
        uow.jobs().insert(&job).await?;
        uow.outbox()
            .enqueue(&[TupleOp::Write(RelationTuple::owner(
                &p.name,
                AuthzKind::Job,
                job.id,
            ))])
            .await?;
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
        let g = self.core.guard("getJob", p)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_VIEW", AuthzKind::Job, job.id)
            .await?;
        Ok(job)
    }

    pub async fn cancel(&self, p: &Principal, id: &str) -> AppResult<Job> {
        let g = self.core.guard("cancelJob", p)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_MANAGE_RUN", AuthzKind::Job, job.id)
            .await?;
        job.cancel(self.core.deps.clock.now())?;
        uow.jobs().update(&job).await?;
        uow.commit().await?;
        Ok(job)
    }

    pub async fn get_permissions(
        &self,
        p: &Principal,
        id: &str,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("getJobPermissions", p)?;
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
        let g = self.core.guard("updateJobPermissions", p)?;
        let parsed: Vec<PermissionsChange<AclLevel>> = changes
            .iter()
            .map(|c| PermissionsChange::parse_acl(&c.principal, &c.add, &c.remove))
            .collect::<Result<_, _>>()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let job = Self::load(uow.as_mut(), id).await?;
        g.check("check job CAN_MANAGE", AuthzKind::Job, job.id)
            .await?;
        let mut ops = Vec::new();
        let tuple = |who: &str, level: AclLevel| -> AppResult<RelationTuple> {
            Ok(RelationTuple::new(
                crate::domain::tuple::user(who),
                level.grant_relation()?,
                object(AuthzKind::Job, job.id),
            ))
        };
        for c in &parsed {
            for level in &c.remove {
                if uow.jobs().acl_remove(job.id, &c.principal, *level).await? {
                    ops.push(TupleOp::Delete(tuple(&c.principal, *level)?));
                }
            }
            for level in &c.add {
                if uow.jobs().acl_add(job.id, &c.principal, *level).await? {
                    ops.push(TupleOp::Write(tuple(&c.principal, *level)?));
                }
            }
        }
        uow.outbox().enqueue(&ops).await?;
        let result = acl(uow.as_mut(), &job).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(result)
    }
}

/// The job's ACL as assignments, the owner shown as IS_OWNER.
async fn acl(uow: &mut dyn UnitOfWork, job: &Job) -> AppResult<Vec<PrivilegeAssignment>> {
    let mut rows = uow.jobs().acl(job.id).await?;
    rows.push((job.owner.clone(), AclLevel::IsOwner));
    let grants = rows
        .into_iter()
        .map(|(principal, level)| crate::domain::Grant {
            principal,
            privilege: level.name().to_string(),
        });
    Ok(crate::domain::privilege::assignments(grants))
}
