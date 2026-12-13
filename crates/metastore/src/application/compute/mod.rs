//! Compute (business-spec compute, workspace_objects compute, ADR-027,
//! ADR-028): engines, computes and their ACLs here; start, stop, attached
//! connection settings, secrets and health in `control`; the scheduler's
//! side (auto-start and auto-stop, claim admission, attached-engine
//! authentication) in `fleet`.
//!
//! Every workspace has a default compute - a managed DuckDB job pool,
//! serverless where the account's mode offers it - created on first use and
//! owned by the reserved principal `system`: every member of the workspace
//! may use it (`workspace#member g_can_use`), workspace admins manage it,
//! nobody can delete it. Jobs that name no compute run there.

mod acl;
pub(crate) mod caps;
mod control;
pub mod fleet;
mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Core;
use crate::domain::compute::lifecycle;
use crate::domain::compute::rules::{self, AccountCompute, ComputePolicy, ComputeRequest, Refusal};
use crate::domain::compute::{
    Compute, ComputeKind, ComputeLevel, ComputeSize, ComputeState, ComputeView, Engine, Placement,
    RunMode,
};
use crate::ports::UnitOfWork;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, Tenant, TupleOp};

pub use control::{ComputeHealth, Connection, IssuedSecret};
use support::{
    NO_WORKSPACE_ACCESS, join_workspace, leave_workspace, view_of, views, warehouses_only,
};

/// createCompute, as received.
#[derive(Clone, Debug, Default)]
pub struct CreateCompute {
    pub name: String,
    pub engine: String,
    pub kind: String,
    pub run_mode: Option<String>,
    pub placement: Option<String>,
    pub size: Option<String>,
    pub max_workers: Option<i32>,
    pub auto_stop_minutes: Option<i32>,
}

/// updateCompute, as received.
#[derive(Clone, Debug, Default)]
pub struct UpdateCompute {
    pub name: Option<String>,
    pub size: Option<String>,
    pub max_workers: Option<i32>,
    pub auto_stop_minutes: Option<i32>,
}

#[derive(Clone)]
pub struct ComputeService {
    core: Arc<Core>,
    /// When the fleet was last sampled for health.
    last_sample: Arc<Mutex<Option<DateTime<Utc>>>>,
    /// When each attached compute's call was last recorded.
    seen: Arc<Mutex<HashMap<Uuid, DateTime<Utc>>>>,
}

/// The business-spec error of a refused request.
fn refused(r: Refusal) -> AppError {
    match r {
        Refusal::Invalid(m) => AppError::InvalidParameter(m),
        Refusal::EngineDisabled(e) => AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: the {} add-on is not enabled for this account.",
            e.as_str()
        )),
        Refusal::NotAvailable(m) => AppError::FailedPrecondition(m),
        Refusal::Quota(m) => AppError::ResourceExhausted(m),
    }
}

fn parse_request(req: CreateCompute) -> AppResult<ComputeRequest> {
    let size = req.size.as_deref().map(ComputeSize::parse).transpose()?;
    Ok(ComputeRequest {
        engine: Engine::parse(&req.engine)?,
        kind: ComputeKind::parse(&req.kind)?,
        run_mode: RunMode::parse(req.run_mode.as_deref().unwrap_or("managed"))?,
        placement: Placement::parse(req.placement.as_deref().unwrap_or("classic"))?,
        size,
        max_workers: req.max_workers,
        auto_stop_minutes: req.auto_stop_minutes,
        name: req.name,
    })
}

/// The account's mode and enabled engines from its record; an account
/// without one (a process that predates the registry) gets the process's
/// mode and DuckDB only.
pub(super) async fn account_profile(core: &Core, account: Uuid) -> AppResult<AccountCompute> {
    let record = core.deps.tenancy.accounts.get(account).await?;
    Ok(match record {
        Some(a) => AccountCompute::of(&a),
        None => AccountCompute {
            mode: core.deps.settings.deployment_mode,
            add_ons: vec![],
            worker_quota: rules::DEFAULT_WORKER_QUOTA,
        },
    })
}

/// The compute `id` of the calling workspace, or NOT_FOUND.
pub(super) async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Compute> {
    let uuid = Uuid::parse_str(id).map_err(|_| AppError::not_found(Missing::Compute, id))?;
    uow.computes()
        .get(uuid)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Compute, id))
}

/// The tuples of the workspace's default compute: its workspace link, and
/// CAN_USE for every member of the workspace.
fn default_tuples(c: &Compute) -> Vec<TupleOp> {
    let on = object(AuthzKind::Compute, c.id);
    let members = format!("{}#member", object(AuthzKind::Workspace, c.workspace_id));
    vec![
        TupleOp::Write(RelationTuple::workspace(
            AuthzKind::Compute,
            c.id,
            c.workspace_id,
        )),
        TupleOp::Write(RelationTuple::new(members, "g_can_use", on)),
    ]
}

/// The workspace's default compute, created on first use (in `uow`; the
/// caller commits).
pub(super) async fn ensure_default(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    tenant: Tenant,
) -> AppResult<Compute> {
    if let Some(c) = uow.computes().default_compute().await? {
        return Ok(c);
    }
    let profile = account_profile(core, tenant.account_id).await?;
    let serverless = rules::offers_serverless(profile.mode);
    let c = Compute::default_for(core.new_id(), tenant.workspace_id, serverless, core.now());
    if uow.computes().insert_default(&c).await? {
        uow.outbox().enqueue(&default_tuples(&c)).await?;
        return Ok(c);
    }
    // Another request created it first.
    uow.computes()
        .default_compute()
        .await?
        .ok_or_else(|| AppError::internal("the default compute vanished"))
}

/// RESOURCE_EXHAUSTED when running `c` would take the account past its
/// worker quota; only managed computes that are on hold workers. Each
/// workspace's default compute is the platform's, outside the quota.
pub(super) async fn within_quota(core: &Core, account: Uuid, c: &Compute) -> AppResult<()> {
    if c.run_mode != RunMode::Managed || c.is_default {
        return Ok(());
    }
    let profile = account_profile(core, account).await?;
    let others = core
        .deps
        .compute
        .configured_workers(account, Some(c.id))
        .await?;
    rules::check_quota(&profile, others, i64::from(c.max_workers)).map_err(refused)
}

/// Put a job on a compute (the workspace's default when None) and start
/// the compute when it is stopped (business-spec compute.rules).
pub(super) async fn place_job(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    tenant: Tenant,
    job: Uuid,
    compute: Option<Compute>,
) -> AppResult<Uuid> {
    let compute = match compute {
        Some(c) => c,
        None => ensure_default(core, uow, tenant).await?,
    };
    uow.computes().assign_job(job, compute.id).await?;
    if lifecycle::starts_on_job(compute.state) {
        within_quota(core, tenant.account_id, &compute).await?;
        caps::admit_start(core, tenant.account_id, &compute).await?;
        uow.computes()
            .set_state(
                compute.id,
                &[ComputeState::Stopped, ComputeState::Error],
                ComputeState::Starting,
                "started by a queued job",
            )
            .await?;
    }
    Ok(compute.id)
}

/// A compute a job may name: the caller may use it, and it is a managed
/// DuckDB job pool (the only computes the platform runs jobs on today).
pub(super) async fn usable_for_jobs(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    id: &str,
) -> AppResult<Compute> {
    let c = load(uow, id).await?;
    let p = g.principal();
    let question = Question::new(
        ComputeLevel::CanUse.check_relation(),
        AuthzKind::Compute,
        c.id,
    );
    let usable = g.explain(&p.name, &[question]).await?;
    if usable.first() != Some(&true) {
        return Err(AppError::PermissionDenied(
            "PERMISSION_DENIED: you do not have CAN_USE on this compute.".into(),
        ));
    }
    if !c.is_managed() || c.kind != ComputeKind::JobPool || c.engine != Engine::Duckdb {
        return Err(AppError::invalid(
            "INVALID_PARAMETER_VALUE: jobs run on managed DuckDB job pools only",
        ));
    }
    Ok(c)
}

impl ComputeService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        ComputeService {
            core,
            last_sample: Arc::new(Mutex::new(None)),
            seen: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    async fn profile(&self, p: &Principal) -> AppResult<AccountCompute> {
        account_profile(&self.core, p.tenant.account_id).await
    }

    /// The engines the calling workspace's account may use.
    pub async fn engines(&self, p: &Principal) -> AppResult<Vec<Engine>> {
        let g = self.core.guard("listEngines", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        Ok(self.profile(p).await?.engines())
    }

    /// Computes of the calling workspace the caller can use (workspace
    /// admins manage every one, so they see all), by name.
    pub async fn list(
        &self,
        p: &Principal,
        engine: Option<&str>,
        kind: Option<&str>,
    ) -> AppResult<Vec<ComputeView>> {
        let g = self.core.guard("listComputes", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let engine = engine.map(Engine::parse).transpose()?;
        let kind = kind.map(ComputeKind::parse).transpose()?;
        // Commit the default first: its tuples must reach OpenFGA before
        // the listing is filtered by them.
        let mut uow = self.core.begin(p.tenant).await?;
        ensure_default(&self.core, uow.as_mut(), p.tenant).await?;
        self.core.commit(uow, p.tenant).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let only = warehouses_only(uow.as_mut(), p).await?;
        if only && kind == Some(ComputeKind::JobPool) {
            return Ok(Vec::new());
        }
        let kind = if only {
            Some(ComputeKind::SqlWarehouse)
        } else {
            kind
        };
        let rows = uow.computes().list(engine, kind).await?;
        let shown = views(&g, uow.as_mut(), rows).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(shown
            .into_iter()
            .filter(|v| v.caller_level.is_some())
            .collect())
    }

    /// Record the compute, make the caller IS_OWNER; an attached compute
    /// also gets its compute principal, a member of the workspace.
    pub async fn create(&self, p: &Principal, req: CreateCompute) -> AppResult<ComputeView> {
        let g = self.core.guard("createCompute", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let req = parse_request(req)?;
        super::wsobjects::may_create_compute(&self.core, p).await?;
        let profile = self.profile(p).await?;
        let ask = crate::domain::wsobjects::PolicyAsk {
            engine: req.engine,
            placement: req.placement,
            size: req.size,
            max_workers: req.max_workers.unwrap_or(1),
            auto_stop_minutes: req.auto_stop_minutes.unwrap_or(30),
        };
        let policy = super::wsobjects::policy_for(&self.core, &g, p, &ask).await?;
        // A new compute is stopped and holds no workers: the quota is
        // checked when it starts.
        let shape = rules::validate(&req, &profile, &policy).map_err(refused)?;
        let compute = self.new_compute(p, req, shape);
        let id = compute.id;
        let mut uow = self.core.begin(p.tenant).await?;
        uow.computes().insert(&compute).await?;
        let mut ops = vec![
            TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::Compute, id)),
            TupleOp::Write(RelationTuple::workspace(
                AuthzKind::Compute,
                id,
                compute.workspace_id,
            )),
        ];
        if let Some(principal) = &compute.principal {
            ops.extend(join_workspace(uow.as_mut(), compute.workspace_id, principal).await?);
        }
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(ComputeView {
            compute,
            running_jobs: 0,
            queued_jobs: 0,
            caller_level: Some(ComputeLevel::IsOwner),
        })
    }

    /// A new, stopped compute of the caller; an attached one gets its
    /// principal and client id.
    fn new_compute(
        &self,
        p: &Principal,
        req: ComputeRequest,
        shape: rules::ComputeShape,
    ) -> Compute {
        let id = self.core.new_id();
        let attached = req.run_mode == RunMode::Attached;
        Compute {
            id,
            workspace_id: p.tenant.workspace_id,
            name: req.name,
            engine: req.engine,
            kind: req.kind,
            run_mode: req.run_mode,
            placement: req.placement,
            size: shape.size,
            max_workers: shape.max_workers,
            auto_stop_minutes: shape.auto_stop_minutes,
            state: ComputeState::Stopped,
            state_message: None,
            is_default: false,
            principal: attached.then(|| Compute::principal_name(id)),
            client_id: attached.then(|| self.core.new_id()),
            owner: p.name.clone(),
            created_at: self.core.now(),
            created_by: p.name.clone(),
            last_heartbeat_at: None,
        }
    }

    /// The caller's compute in the calling workspace.
    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<ComputeView> {
        let g = self.core.guard("getCompute", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = load(uow.as_mut(), id).await?;
        if c.kind != ComputeKind::SqlWarehouse && warehouses_only(uow.as_mut(), p).await? {
            return Err(AppError::PermissionDenied(NO_WORKSPACE_ACCESS.into()));
        }
        g.check("check compute CAN_USE", AuthzKind::Compute, c.id)
            .await?;
        view_of(&g, uow.as_mut(), c).await
    }

    /// Rename or resize; engine, kind and run mode are fixed. A new size
    /// applies to the next worker the compute starts.
    pub async fn update(
        &self,
        p: &Principal,
        id: &str,
        req: UpdateCompute,
    ) -> AppResult<ComputeView> {
        let g = self.core.guard("updateCompute", p).await?;
        let size = req.size.as_deref().map(ComputeSize::parse).transpose()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut c = load(uow.as_mut(), id).await?;
        g.check("check compute CAN_MANAGE", AuthzKind::Compute, c.id)
            .await?;
        let before = (c.size, c.max_workers, c.auto_stop_minutes);
        let grows = self.apply_update(&mut c, req, size)?;
        if before != (c.size, c.max_workers, c.auto_stop_minutes) {
            let ask = crate::domain::wsobjects::PolicyAsk {
                engine: c.engine,
                placement: c.placement,
                size: c.size,
                max_workers: c.max_workers,
                auto_stop_minutes: c.auto_stop_minutes,
            };
            super::wsobjects::policy_for(&self.core, &g, p, &ask).await?;
        }
        if grows && !lifecycle::starts_on_job(c.state) {
            within_quota(&self.core, p.tenant.account_id, &c).await?;
        }
        uow.computes().update(&c).await?;
        let view = view_of(&g, uow.as_mut(), c).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(view)
    }

    /// Apply the fields of an update; true when the compute now asks for
    /// more workers than before.
    fn apply_update(
        &self,
        c: &mut Compute,
        req: UpdateCompute,
        size: Option<ComputeSize>,
    ) -> AppResult<bool> {
        if let Some(name) = req.name.filter(|n| *n != c.name) {
            if c.is_default {
                return Err(AppError::invalid(
                    "INVALID_PARAMETER_VALUE: the default compute keeps its name",
                ));
            }
            rules::check_name(&name).map_err(refused)?;
            c.name = name;
        }
        if size.is_some() && !c.is_managed() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: an attached compute has no size",
            ));
        }
        let before = c.max_workers;
        c.size = size.or(c.size);
        c.max_workers = req.max_workers.unwrap_or(c.max_workers);
        c.auto_stop_minutes = req.auto_stop_minutes.unwrap_or(c.auto_stop_minutes);
        rules::check_limits(
            &ComputePolicy::default(),
            c.size,
            c.max_workers,
            c.auto_stop_minutes,
        )
        .map_err(refused)?;
        Ok(c.is_managed() && c.max_workers > before)
    }

    /// Delete a compute that runs and queues no job; an attached compute's
    /// principal leaves the workspace (deactivated).
    pub async fn delete(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.core.guard("deleteCompute", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = load(uow.as_mut(), id).await?;
        g.check("check compute IS_OWNER", AuthzKind::Compute, c.id)
            .await?;
        let counts = uow.computes().job_counts(&[c.id]).await?;
        if counts.iter().any(|n| n.running + n.queued > 0) {
            return Err(AppError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: compute {} still runs or queues jobs; stop it and wait for them",
                c.name
            )));
        }
        let mut ops = acl::revoke_all(uow.as_mut(), c.id).await?;
        ops.push(TupleOp::Delete(RelationTuple::owner(
            &c.owner,
            AuthzKind::Compute,
            c.id,
        )));
        ops.push(TupleOp::Delete(RelationTuple::workspace(
            AuthzKind::Compute,
            c.id,
            c.workspace_id,
        )));
        if let Some(principal) = &c.principal {
            ops.extend(leave_workspace(uow.as_mut(), c.workspace_id, principal).await?);
        }
        uow.computes().delete(c.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }
}
