//! Start, stop, attached-engine connection settings and secrets, and
//! health (insights.compute_health) of one compute.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{ComputeService, load, view_of};
use crate::domain::compute::connection::{self, CatalogUrls};
use crate::domain::compute::{
    Compute, ComputeState, ComputeView, Engine, HealthSample, StateEvent,
};
use crate::ports::UnitOfWork;
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// Most catalogs a connection lists.
const CONNECTION_CATALOGS: usize = 1000;
/// Shortest and longest health window (getComputeHealth window_minutes).
const WINDOW_MINUTES: std::ops::RangeInclusive<i64> = 5..=10_080;

/// getComputeConnection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub engine: Engine,
    pub principal: String,
    pub client_id: Uuid,
    pub uc_url: String,
    pub iceberg_rest_url: String,
    pub catalogs: Vec<String>,
    pub properties: BTreeMap<String, String>,
}

/// rotateComputeSecret: shown once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedSecret {
    pub client_id: Uuid,
    pub client_secret: String,
}

/// getComputeHealth (worker CPU, memory and spill are not measured yet).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeHealth {
    pub compute_id: Uuid,
    pub state: ComputeState,
    pub timeline: Vec<StateEvent>,
    pub running_jobs: i64,
    pub queued_jobs: i64,
    pub failures: i64,
    /// Times the compute went from error back to starting in the window.
    pub restarts: i64,
    pub samples: Vec<HealthSample>,
    /// The attached engine's principal, or the data plane's agents.
    pub agents: Vec<(String, Option<DateTime<Utc>>, bool)>,
}

fn managed_only(c: &Compute, op: &str) -> AppResult<()> {
    if c.is_managed() {
        return Ok(());
    }
    Err(AppError::FailedPrecondition(format!(
        "FAILED_PRECONDITION: an attached compute has no {op}; its state follows its engine's calls"
    )))
}

fn attached_only(c: &Compute) -> AppResult<(String, Uuid)> {
    match (&c.principal, c.client_id) {
        (Some(principal), Some(client_id)) => Ok((principal.clone(), client_id)),
        _ => Err(AppError::FailedPrecondition(
            "FAILED_PRECONDITION: only an attached compute has a connection and a secret".into(),
        )),
    }
}

/// Catalogs the compute principal can use from its workspace, by name.
async fn reachable_catalogs(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    principal: &str,
) -> AppResult<Vec<String>> {
    let Some(metastore) = uow.catalogs().metastore().await? else {
        return Ok(vec![]);
    };
    let catalogs = uow
        .catalogs()
        .list_catalogs(metastore.id, None, CONNECTION_CATALOGS)
        .await?;
    let questions: Vec<Question> = catalogs
        .iter()
        .map(|c| Question::new("can_use_catalog", AuthzKind::Catalog, c.id))
        .collect();
    let usable = g.explain(principal, &questions).await?;
    Ok(catalogs
        .into_iter()
        .zip(usable)
        .filter_map(|(c, ok)| ok.then_some(c.name))
        .collect())
}

impl ComputeService {
    /// Move a compute between states under a declared CAN_MANAGE check.
    async fn change_state(
        &self,
        p: &Principal,
        op: &'static str,
        id: &str,
        (from, to, message): (&[ComputeState], ComputeState, &str),
    ) -> AppResult<ComputeView> {
        let g = self.core.guard(op, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut c = load(uow.as_mut(), id).await?;
        g.check("check compute CAN_MANAGE", AuthzKind::Compute, c.id)
            .await?;
        managed_only(
            &c,
            if to == ComputeState::Starting {
                "start"
            } else {
                "stop"
            },
        )?;
        if to == ComputeState::Starting && from.contains(&c.state) {
            super::within_quota(&self.core, p.tenant.account_id, &c).await?;
            super::caps::admit_start(&self.core, p.tenant.account_id, &c).await?;
        }
        if uow.computes().set_state(c.id, from, to, message).await? {
            c.state = to;
            c.state_message = Some(message.to_string());
        }
        let view = view_of(&g, uow.as_mut(), c).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(view)
    }

    /// Start a stopped managed compute; a no-op when it already runs.
    pub async fn start(&self, p: &Principal, id: &str) -> AppResult<ComputeView> {
        let from = [ComputeState::Stopped, ComputeState::Error];
        let change = (&from[..], ComputeState::Starting, "started by a user");
        self.change_state(p, "startCompute", id, change).await
    }

    /// Stop a managed compute after its running jobs finish.
    pub async fn stop(&self, p: &Principal, id: &str) -> AppResult<ComputeView> {
        let from = [ComputeState::Starting, ComputeState::Running];
        let change = (&from[..], ComputeState::Stopping, "stopped by a user");
        self.change_state(p, "stopCompute", id, change).await
    }

    /// How to plug an attached engine into the catalog (no secret).
    pub async fn connection(&self, p: &Principal, id: &str) -> AppResult<Connection> {
        let g = self.core.guard("getComputeConnection", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = load(uow.as_mut(), id).await?;
        g.check("check compute CAN_MANAGE", AuthzKind::Compute, c.id)
            .await?;
        let (principal, client_id) = attached_only(&c)?;
        let catalogs = reachable_catalogs(&g, uow.as_mut(), &principal).await?;
        let endpoints = CatalogUrls::under(&self.core.deps.settings.public_url);
        Ok(Connection {
            engine: c.engine,
            properties: connection::properties(c.engine, &endpoints, client_id, &catalogs),
            principal,
            client_id,
            uc_url: endpoints.uc_url,
            iceberg_rest_url: endpoints.iceberg_rest_url,
            catalogs,
        })
    }

    /// Issue a new secret (shown once); the previous one stops working.
    pub async fn rotate_secret(&self, p: &Principal, id: &str) -> AppResult<IssuedSecret> {
        let g = self.core.guard("rotateComputeSecret", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = load(uow.as_mut(), id).await?;
        g.check("check compute IS_OWNER", AuthzKind::Compute, c.id)
            .await?;
        let (_, client_id) = attached_only(&c)?;
        let secret = connection::secret_from(self.core.new_id(), self.core.new_id());
        uow.computes()
            .set_secret(c.id, &connection::secret_hash(&secret))
            .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(IssuedSecret {
            client_id,
            client_secret: secret,
        })
    }

    /// State timeline, job counts, failures and samples of the last
    /// `window_minutes` (default 60).
    pub async fn health(
        &self,
        p: &Principal,
        id: &str,
        window_minutes: Option<i64>,
    ) -> AppResult<ComputeHealth> {
        let g = self.core.guard("getComputeHealth", p).await?;
        let window = window_minutes.unwrap_or(60);
        if !WINDOW_MINUTES.contains(&window) {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: window_minutes must be between 5 and 10080",
            ));
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let c = load(uow.as_mut(), id).await?;
        g.check("check compute CAN_MONITOR", AuthzKind::Compute, c.id)
            .await?;
        let since = self.core.now() - Duration::minutes(window);
        let counts = uow.computes().job_counts(&[c.id]).await?;
        let counts = counts.first().copied().unwrap_or_default();
        let timeline = uow.computes().timeline(c.id, since).await?;
        let restarts = restarts(&timeline);
        Ok(ComputeHealth {
            compute_id: c.id,
            state: c.state,
            failures: uow.computes().failures(c.id, since).await?,
            samples: uow.computes().samples(c.id, since).await?,
            agents: self.agents_of(p, &c).await?,
            running_jobs: counts.running,
            queued_jobs: counts.queued,
            restarts,
            timeline,
        })
    }

    /// The attached engine's principal, or the agents of the workspace's
    /// data plane (R-11: never another account's), connected or not.
    async fn agents_of(
        &self,
        p: &Principal,
        c: &Compute,
    ) -> AppResult<Vec<(String, Option<DateTime<Utc>>, bool)>> {
        if let Some(principal) = &c.principal {
            let connected = c.state == ComputeState::Running;
            return Ok(vec![(principal.clone(), c.last_heartbeat_at, connected)]);
        }
        let planes = &self.core.deps.tenancy.planes;
        let ids = planes
            .agents_for_workspace(p.tenant.account_id, p.tenant.workspace_id)
            .await?;
        let live = self.core.deps.agents.connected();
        Ok(ids
            .into_iter()
            .map(|id| {
                let seen = live.iter().filter(|a| a.agent_id == id);
                let last = seen.filter_map(|a| a.last_heartbeat_at).max();
                let connected = live.iter().any(|a| a.agent_id == id);
                (id, last, connected)
            })
            .collect())
    }
}

fn restarts(timeline: &[StateEvent]) -> i64 {
    let n = timeline
        .windows(2)
        .filter(|w| w[0].state == ComputeState::Error && w[1].state == ComputeState::Starting)
        .count();
    i64::try_from(n).unwrap_or(i64::MAX)
}
