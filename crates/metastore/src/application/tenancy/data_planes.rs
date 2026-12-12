//! Data planes (business-spec tenancy.data_planes, R-11): an account's
//! registrations in the account console, the admission of an agent on the
//! agent stream, and which connected agents serve an account.

use std::collections::BTreeSet;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::super::Core;
use super::provisioning::is_bootstrap;
use super::{load, serves};
use crate::domain::data_plane::{
    PlaneUrls, managed_plane_id, validate_identity, validate_plane_name,
};
use crate::domain::{
    Account, Admission, ConnectedAgent, DataPlane, DeploymentMode, PlaneAgent, PlaneKind, Refusal,
};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal};

/// One registered agent as listDataPlaneRegistrations shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredAgent {
    pub identity: String,
    pub revoked: bool,
    pub connected: bool,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
}

/// A data plane with the live state of its agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaneView {
    pub id: Uuid,
    pub name: String,
    pub kind: PlaneKind,
    pub agents: Vec<RegisteredAgent>,
    /// The plane's gateway URLs; None = the platform default.
    pub urls: PlaneUrls,
}

/// updateDataPlaneAgents' request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentChange {
    pub add: Vec<String>,
    pub revoke: Vec<String>,
}

#[derive(Clone)]
pub struct DataPlaneService {
    core: Arc<Core>,
}

fn view(plane: DataPlane, connected: &[ConnectedAgent]) -> PlaneView {
    let agents = plane
        .agents
        .into_iter()
        .map(|a: PlaneAgent| {
            let live = connected
                .iter()
                .filter(|c| c.agent_id == a.identity)
                .max_by_key(|c| c.last_heartbeat_at);
            RegisteredAgent {
                revoked: a.is_revoked(),
                connected: live.is_some() && !a.is_revoked(),
                last_heartbeat_at: live.and_then(|c| c.last_heartbeat_at),
                identity: a.identity,
            }
        })
        .collect();
    PlaneView {
        id: plane.id,
        name: plane.name,
        kind: plane.kind,
        agents,
        urls: plane.urls,
    }
}

/// Live identities of the planes whose agents serve `account`: the managed
/// plane's outside hybrid (and for the bootstrap account), plus the
/// account's own planes.
pub(crate) async fn serving_identities(
    core: &Core,
    account: &Account,
) -> AppResult<BTreeSet<String>> {
    let planes = &core.deps.tenancy.planes;
    let mut out = BTreeSet::new();
    let mut all = planes.of_account(account.id).await?;
    if account.mode.uses_managed_plane() || is_bootstrap(core, account) {
        all.extend(planes.get(managed_plane_id()).await?);
    }
    for plane in all {
        for a in plane.agents.into_iter().filter(|a| !a.is_revoked()) {
            out.insert(a.identity);
        }
    }
    Ok(out)
}

impl DataPlaneService {
    pub(in crate::application) fn new(core: Arc<Core>) -> Self {
        DataPlaneService { core }
    }

    async fn admin_account(&self, op: &'static str, p: &Principal) -> AppResult<Account> {
        let g = self.core.guard(op, p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        load(&self.core, p.tenant.account_id).await
    }

    /// listDataPlaneRegistrations: the account's own planes, by name.
    pub async fn registrations(&self, p: &Principal) -> AppResult<Vec<PlaneView>> {
        let account = self.admin_account("listDataPlaneRegistrations", p).await?;
        let connected = self.core.deps.agents.connected();
        let planes = self.core.deps.tenancy.planes.of_account(account.id).await?;
        Ok(planes.into_iter().map(|pl| view(pl, &connected)).collect())
    }

    /// registerDataPlane: a customer plane of a hybrid account with its
    /// first agent. The first plane takes the unassigned default workspace.
    pub async fn register(
        &self,
        p: &Principal,
        name: &str,
        identity: &str,
    ) -> AppResult<PlaneView> {
        self.register_with(p, (name, identity), PlaneUrls::default())
            .await
    }

    /// registerDataPlane with the plane's own gateway URLs (phase 10;
    /// None = the platform default).
    pub async fn register_with(
        &self,
        p: &Principal,
        (name, identity): (&str, &str),
        urls: PlaneUrls,
    ) -> AppResult<PlaneView> {
        let account = self.admin_account("registerDataPlane", p).await?;
        if account.mode != DeploymentMode::Hybrid {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: only hybrid accounts register data planes; account {} is {}",
                account.name,
                account.mode.as_str()
            )));
        }
        validate_plane_name(name)?;
        validate_identity(identity)?;
        let urls = urls.validated()?;
        let now = self.core.now();
        let plane = DataPlane {
            id: self.core.new_id(),
            account_id: Some(account.id),
            name: name.to_string(),
            kind: PlaneKind::Customer,
            urls,
            agents: vec![PlaneAgent {
                identity: identity.to_string(),
                added_at: now,
                revoked_at: None,
            }],
        };
        let planes = &self.core.deps.tenancy.planes;
        planes.register(&plane, &p.name).await?;
        planes.assign_unplaced(account.id, plane.id).await?;
        Ok(view(plane, &self.core.deps.agents.connected()))
    }

    /// updateDataPlaneAgents: add identities or revoke them; a revoked
    /// agent's streams close at once.
    pub async fn update_agents(
        &self,
        p: &Principal,
        id: &str,
        change: &AgentChange,
    ) -> AppResult<PlaneView> {
        let account = self.admin_account("updateDataPlaneAgents", p).await?;
        let missing = || AppError::not_found(Missing::DataPlane, id);
        let plane_id = Uuid::parse_str(id).map_err(|_| missing())?;
        let planes = &self.core.deps.tenancy.planes;
        let plane = planes
            .get(plane_id)
            .await?
            .filter(|pl| pl.account_id == Some(account.id))
            .ok_or_else(missing)?;
        for identity in change.add.iter().chain(&change.revoke) {
            validate_identity(identity)?;
        }
        if let Some(stranger) = change
            .revoke
            .iter()
            .find(|r| !plane.agents.iter().any(|a| &a.identity == *r))
        {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: agent {stranger} is not registered on this data plane"
            )));
        }
        let now = self.core.now();
        planes
            .change_agents(&plane, &change.add, &change.revoke, (&p.name, now))
            .await?;
        for identity in &change.revoke {
            self.core.deps.agents.disconnect(identity);
        }
        let plane = planes.get(plane.id).await?.ok_or_else(missing)?;
        Ok(view(plane, &self.core.deps.agents.connected()))
    }

    /// The agent stream's admission (R-11): a registered, unrevoked
    /// identity whose plane serves an account of this process. `open` says
    /// whether a stream of this identity is already open.
    pub async fn admit(&self, identity: &str, open: bool) -> AppResult<Result<Admission, Refusal>> {
        let Some(admission) = self.core.deps.tenancy.planes.admission(identity).await? else {
            return Ok(Err(Refusal::NotRegistered));
        };
        if let Some(account) = admission.account_id {
            let served = self
                .core
                .deps
                .tenancy
                .accounts
                .get(account)
                .await?
                .is_some_and(|a| serves(&self.core, &a));
            if !served {
                return Ok(Err(Refusal::NotRegistered));
            }
        }
        if open {
            return Ok(Err(Refusal::Duplicate));
        }
        Ok(Ok(admission))
    }
}
