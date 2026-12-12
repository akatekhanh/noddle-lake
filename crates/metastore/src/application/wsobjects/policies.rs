//! Compute policies (workspace_objects.compute_policy): workspace admins
//! create and edit them, CAN_USE lets a principal create compute under one.
//! createCompute and a resize (updateCompute) look the policy up here.

use uuid::Uuid;

use super::WorkspaceObjectService;
use crate::application::Core;
use crate::domain::compute::rules::ComputePolicy;
use crate::domain::identity::{ObjectAclRow, PolicyRecord};
use crate::domain::wsobjects::{PolicyAsk, check_policy, grant_relation, limits, misfit};
use lake_kernel::application::{AppError, AppResult, Guard, Missing, Question};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

fn not_found(id: &str) -> AppError {
    AppError::not_found(Missing::Object("compute_policy"), id)
}

async fn is_admin(g: &Guard<'_>, p: &Principal) -> AppResult<bool> {
    let q = Question::new(
        "can_workspace_admin",
        AuthzKind::Workspace,
        p.tenant.workspace_id,
    );
    Ok(g.explain(&p.name, &[q]).await?.first() == Some(&true))
}

/// The policy limits a compute request falls under. A workspace without
/// policies, and a WORKSPACE_ADMIN, get the default limits; anyone else
/// needs CAN_USE on a policy the request fits (PERMISSION_DENIED without
/// one, INVALID_PARAMETER_VALUE when none fits).
pub(crate) async fn policy_for(
    core: &Core,
    g: &Guard<'_>,
    p: &Principal,
    ask: &PolicyAsk,
) -> AppResult<ComputePolicy> {
    let mut uow = core.begin(p.tenant).await?;
    let records = uow
        .workspace_objects()
        .policies(p.tenant.workspace_id)
        .await?;
    if records.is_empty() || is_admin(g, p).await? {
        return Ok(ComputePolicy::default());
    }
    let questions: Vec<Question> = records
        .iter()
        .map(|r| Question::new("can_use", AuthzKind::ComputePolicy, r.id))
        .collect();
    let usable = g.explain(&p.name, &questions).await?;
    let mut first_misfit = None;
    for (r, ok) in records.iter().zip(usable) {
        if !ok {
            continue;
        }
        match misfit(r, ask) {
            None => return Ok(limits(r)),
            Some(why) => {
                first_misfit.get_or_insert(why);
            }
        }
    }
    match first_misfit {
        Some(why) => Err(AppError::invalid(format!("INVALID_PARAMETER_VALUE: {why}"))),
        None => Err(AppError::PermissionDenied(
            "PERMISSION_DENIED: creating compute here needs CAN_USE on a compute policy.".into(),
        )),
    }
}

/// createCompute needs ALLOW_COMPUTE_CREATE (WORKSPACE_ADMINs hold it);
/// a workspace without assignments grants every entitlement.
pub(crate) async fn may_create_compute(core: &Core, p: &Principal) -> AppResult<()> {
    let mut uow = core.begin(p.tenant).await?;
    let ws = p.tenant.workspace_id;
    let held = crate::application::identity::entitlements(uow.as_mut(), ws, &p.name).await?;
    if held.holds(crate::domain::identity::Entitlement::AllowComputeCreate) {
        return Ok(());
    }
    Err(AppError::PermissionDenied(
        "PERMISSION_DENIED: creating compute needs WORKSPACE_ADMIN or the ALLOW_COMPUTE_CREATE entitlement."
            .into(),
    ))
}

impl WorkspaceObjectService {
    async fn admin_guard<'a>(&'a self, op: &'static str, p: &'a Principal) -> AppResult<Guard<'a>> {
        let g = self.core.guard(op, p).await?;
        let ws = p.tenant.workspace_id;
        g.check("check workspace WORKSPACE_ADMIN", AuthzKind::Workspace, ws)
            .await?;
        Ok(g)
    }

    /// Policies the caller can use (every one for a WORKSPACE_ADMIN).
    pub async fn list_policies(&self, p: &Principal) -> AppResult<Vec<PolicyRecord>> {
        let g = self.core.guard("listComputePolicies", p).await?;
        let ws = p.tenant.workspace_id;
        g.check("check workspace MEMBER", AuthzKind::Workspace, ws)
            .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let records = uow.workspace_objects().policies(ws).await?;
        if records.is_empty() || is_admin(&g, p).await? {
            return Ok(records);
        }
        let questions: Vec<Question> = records
            .iter()
            .map(|r| Question::new("can_use", AuthzKind::ComputePolicy, r.id))
            .collect();
        let usable = g.explain(&p.name, &questions).await?;
        Ok(records
            .into_iter()
            .zip(usable)
            .filter_map(|(r, ok)| ok.then_some(r))
            .collect())
    }

    /// A new policy, linked to the workspace; nobody but admins can use it
    /// until CAN_USE is granted through the permissions API.
    pub async fn create_policy(
        &self,
        p: &Principal,
        mut req: PolicyRecord,
    ) -> AppResult<PolicyRecord> {
        self.admin_guard("createComputePolicy", p).await?;
        req.id = self.core.new_id();
        req.workspace_id = p.tenant.workspace_id;
        req.name = req.name.trim().to_string();
        check_policy(&req)?;
        let mut uow = self.core.begin(p.tenant).await?;
        uow.workspace_objects().save_policy(&req).await?;
        let link = RelationTuple::workspace(AuthzKind::ComputePolicy, req.id, req.workspace_id);
        uow.outbox().enqueue(&[TupleOp::Write(link)]).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(req)
    }

    /// Replace a policy's limits; computes created under it keep running
    /// and meet the new limits on their next resize.
    pub async fn update_policy(
        &self,
        p: &Principal,
        id: &str,
        mut req: PolicyRecord,
    ) -> AppResult<PolicyRecord> {
        self.admin_guard("updateComputePolicy", p).await?;
        let uuid = Uuid::parse_str(id).map_err(|_| not_found(id))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let old = uow.workspace_objects().policy(uuid).await?;
        let old = old
            .filter(|o| o.workspace_id == p.tenant.workspace_id)
            .ok_or_else(|| not_found(id))?;
        req.id = old.id;
        req.workspace_id = old.workspace_id;
        req.name = req.name.trim().to_string();
        check_policy(&req)?;
        uow.workspace_objects().save_policy(&req).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(req)
    }

    /// Delete a policy and its ACL.
    pub async fn delete_policy(&self, p: &Principal, id: &str) -> AppResult<()> {
        self.admin_guard("deleteComputePolicy", p).await?;
        let uuid = Uuid::parse_str(id).map_err(|_| not_found(id))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let old = uow.workspace_objects().policy(uuid).await?;
        let old = old
            .filter(|o| o.workspace_id == p.tenant.workspace_id)
            .ok_or_else(|| not_found(id))?;
        let on = object(AuthzKind::ComputePolicy, old.id);
        let mut ops = vec![TupleOp::Delete(RelationTuple::workspace(
            AuthzKind::ComputePolicy,
            old.id,
            old.workspace_id,
        ))];
        ops.extend(drop_acl(uow.as_mut(), "compute-policies", old.id, &on).await?);
        uow.workspace_objects().delete_policy(old.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }
}

/// Remove every ACL row of an object, returning the tuple deletions.
pub(super) async fn drop_acl(
    uow: &mut dyn crate::ports::UnitOfWork,
    object_type: &str,
    id: Uuid,
    on: &str,
) -> AppResult<Vec<TupleOp>> {
    let mut ops = Vec::new();
    for row in uow.workspace_objects().object_acl(object_type, id).await? {
        uow.workspace_objects().remove_object_acl(&row).await?;
        let t = RelationTuple::new(
            row.subject.clone(),
            grant_relation(&row.level),
            on.to_string(),
        );
        ops.push(TupleOp::Delete(t));
    }
    Ok(ops)
}

/// The ACL row and tuple that give `principal` `level` on an object.
pub(super) fn creator_row(
    object_type: &str,
    id: Uuid,
    principal: &str,
    level: &str,
) -> ObjectAclRow {
    ObjectAclRow {
        object_type: object_type.to_string(),
        object_id: id,
        principal: principal.to_string(),
        level: level.to_string(),
        subject: user(principal),
    }
}
