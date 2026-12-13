//! The account purge's reach into the data planes (ADR-039, agent.proto
//! WorkspacePurge): one `workspace_purge` job per workspace, queued on the
//! workspace's own data plane while the account's records still exist and
//! claimed by an agent of that plane that announces the kind in Hello.
//!
//! Each workspace's job has a fixed id derived from the account and the
//! workspace, so a resumed purge finds the job it queued instead of queueing
//! a second one: pending or running is Pending, succeeded is Done, failed or
//! cancelled is Unavailable with the job's error. A plane whose connected
//! agents do not announce the kind is Unavailable before anything is queued,
//! and a job that is still not finished after the wait is reported as left.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Duration;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::Core;
use crate::application::oltp::claims::{InternalSpec, Rebuilt};
use crate::domain::{Job, JobKind, JobStatus, NewJob};
use crate::ports::purge::{DataPlanePurge, PlaneReach, WorkspacePurge};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::principal::SYSTEM_PRINCIPAL;
use lake_kernel::domain::{AuthzKind, RelationTuple, Tenant, TupleOp};

/// The Hello capability (and job kind) of agents that run workspace purges.
pub const CAPABILITY: &str = "workspace_purge";

/// Attempts of a workspace purge job; every step is idempotent.
const MAX_ATTEMPTS: i32 = 5;

/// Namespace of the purge jobs' ids (a fixed random uuid).
const JOB_NAMESPACE: Uuid = Uuid::from_u128(0x6c1e_1f0a_9d1b_4c55_8a39_2f7e_0b4d_7c21);

/// The one workspace_purge job of `workspace` of `account`.
pub fn job_id(account: Uuid, workspace: Uuid) -> Uuid {
    Uuid::new_v5(
        &JOB_NAMESPACE,
        format!("workspace_purge/{account}/{workspace}").as_bytes(),
    )
}

/// What the job row records; the claim rebuilds the agent spec from it.
fn payload(request: &WorkspacePurge) -> Value {
    json!({
        "account_id": request.account_id.to_string(),
        "workspace_id": request.workspace_id.to_string(),
        "storage_prefixes": request.storage_prefixes,
        "serving": request.serving,
    })
}

fn uuid_at(payload: &Value, key: &str) -> Option<Uuid> {
    Uuid::parse_str(payload.get(key)?.as_str()?).ok()
}

/// The agent spec of a claimed workspace_purge job, from its own payload,
/// which only the purge writes (the kind is internal: submitJob refuses
/// it). The job must run as `system`, in the account it is placed in, on
/// the workspace it names; anything else fails it for good.
pub(crate) fn claim_spec(job: &Job, account: Uuid) -> Rebuilt {
    let refuse = |why: &str| Rebuilt::Refused(format!("workspace_purge: {why}"));
    if job.run_as != SYSTEM_PRINCIPAL {
        return refuse("the job does not run as system");
    }
    let p = &job.payload;
    if uuid_at(p, "account_id") != Some(account) {
        return refuse("the payload names another account");
    }
    if uuid_at(p, "workspace_id") != Some(job.workspace_id) {
        return refuse("the payload names another workspace");
    }
    let prefixes = match p.get("storage_prefixes") {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(_) => None,
    };
    let Some(storage_prefixes) = prefixes else {
        return refuse("storage_prefixes is not a list of strings");
    };
    Rebuilt::Granted(Box::new(InternalSpec {
        workspace_purge: Some(WorkspacePurge {
            account_id: account,
            workspace_id: job.workspace_id,
            storage_prefixes,
            serving: p.get("serving").and_then(Value::as_bool).unwrap_or(false),
        }),
        ..InternalSpec::default()
    }))
}

/// Workspace purges as jobs on the workspaces' data planes, queued
/// through this process's own services.
pub struct PlaneJobLink {
    core: Arc<Core>,
    /// How long a queued job may stay unfinished before what it should
    /// have removed is reported as left (an unreachable data plane).
    wait: Duration,
}

impl PlaneJobLink {
    pub(crate) fn new(core: Arc<Core>, wait: Duration) -> Self {
        PlaneJobLink { core, wait }
    }

    /// Whether a connected agent of the workspace's data plane announces
    /// the kind; Some(reason) when none does.
    async fn unreachable(&self, account: Uuid, workspace: Uuid) -> AppResult<Option<String>> {
        let planes = &self.core.deps.tenancy.planes;
        let identities = planes.agents_for_workspace(account, workspace).await?;
        let connected = self.core.deps.agents.connected();
        let live: Vec<_> = connected
            .iter()
            .filter(|a| identities.contains(&a.agent_id))
            .collect();
        if live
            .iter()
            .any(|a| a.capabilities.iter().any(|c| c == CAPABILITY))
        {
            return Ok(None);
        }
        Ok(Some(match live.len() {
            0 => format!("no agent of the workspace's data plane is connected to run {CAPABILITY}"),
            n => format!(
                "none of the {n} connected agent(s) of the workspace's data plane announces {CAPABILITY}"
            ),
        }))
    }

    /// Record the job and its owner and workspace tuples, run as system.
    async fn queue(&self, request: &WorkspacePurge, id: Uuid) -> AppResult<()> {
        let tenant = Tenant {
            account_id: request.account_id,
            workspace_id: request.workspace_id,
        };
        let new = NewJob {
            id,
            workspace_id: request.workspace_id,
            kind: JobKind::WorkspacePurge,
            owner: SYSTEM_PRINCIPAL.into(),
            payload: payload(request),
            max_attempts: MAX_ATTEMPTS,
        };
        let job = Job::submit(new, self.core.now())?;
        let mut uow = self.core.begin(tenant).await?;
        uow.jobs().insert(&job).await?;
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(RelationTuple::owner(SYSTEM_PRINCIPAL, AuthzKind::Job, id)),
                TupleOp::Write(RelationTuple::workspace(
                    AuthzKind::Job,
                    id,
                    request.workspace_id,
                )),
            ])
            .await?;
        self.core.commit(uow, tenant).await
    }

    /// What the recorded job says.
    fn reach(&self, job: &Job) -> PlaneReach {
        let id = job.id;
        let error = job.error.as_deref().unwrap_or("no error recorded");
        match job.status {
            JobStatus::Succeeded => PlaneReach::Done,
            JobStatus::Failed | JobStatus::Cancelled => PlaneReach::Unavailable(format!(
                "{CAPABILITY} job {id} {}: {error}",
                job.status.as_str()
            )),
            JobStatus::Pending | JobStatus::Running => {
                let waited = self.core.now() - job.created_at;
                if waited < self.wait {
                    return PlaneReach::Pending;
                }
                PlaneReach::Unavailable(format!(
                    "{CAPABILITY} job {id} still {} after {} day(s) (data plane unreachable or failing; last error: {error})",
                    job.status.as_str(),
                    self.wait.num_days()
                ))
            }
        }
    }
}

#[async_trait]
impl DataPlanePurge for PlaneJobLink {
    async fn purge_workspace(&self, request: &WorkspacePurge) -> AppResult<PlaneReach> {
        let id = job_id(request.account_id, request.workspace_id);
        let tenant = Tenant {
            account_id: request.account_id,
            workspace_id: request.workspace_id,
        };
        let existing = self.core.begin(tenant).await?.jobs().get(id).await?;
        if let Some(job) = existing.filter(|j| j.workspace_id == request.workspace_id) {
            return Ok(self.reach(&job));
        }
        if let Some(why) = self
            .unreachable(request.account_id, request.workspace_id)
            .await?
        {
            return Ok(PlaneReach::Unavailable(why));
        }
        match self.queue(request, id).await {
            // Another process queued it first: the same job.
            Ok(()) | Err(AppError::AlreadyExists(_)) => Ok(PlaneReach::Pending),
            Err(e) => Err(e),
        }
    }
}
