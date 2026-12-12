//! Fleet (platform_operations.fleet): managed data planes and byoc
//! deployments with health, version and last seen; releases by channel and
//! ring; each account's ring and maintenance window; feature flags per
//! account. Records only in this phase - a release is not pushed anywhere
//! by them yet.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use super::super::Core;
use super::super::tenancy::load;
use super::staff::{Change, guard, record};
use crate::domain::platform_ops::fleet::{
    AccountRing, AgentStatus, FeatureFlag, FleetSettings, MaintenanceWindow, Release, ReleaseRing,
    ReleaseTrack, check_flag,
};
use crate::domain::{Account, ConnectedAgent};
use crate::ports::platform_ops::FleetPlane;
use lake_kernel::application::{AppError, AppResult, Missing};

/// Accounts one fleet overview covers.
const MAX_ACCOUNTS: usize = 1000;

/// One registered agent with what is known of it.
#[derive(Clone, Debug, PartialEq)]
pub struct FleetAgent {
    pub identity: String,
    pub revoked: bool,
    /// Connected to this process's agent stream now.
    pub live: Option<ConnectedAgent>,
    /// Last snapshot (any process), when there is one.
    pub status: Option<AgentStatus>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaneView {
    pub plane: FleetPlane,
    pub agents: Vec<FleetAgent>,
}

/// An account's fleet settings, its release target and flags.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountFleet {
    pub account: Account,
    pub workspace_count: i64,
    pub settings: FleetSettings,
    /// The newest release its channel and ring take.
    pub target: Option<Release>,
    pub in_window_now: bool,
    pub flags: Vec<FeatureFlag>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FleetOverview {
    pub planes: Vec<PlaneView>,
    pub accounts: Vec<AccountFleet>,
    pub releases: Vec<Release>,
}

/// updateAccountFleetSettings' request; absent fields keep their value.
#[derive(Clone, Debug, Default)]
pub struct SettingsChange {
    pub channel: Option<String>,
    pub ring: Option<String>,
    pub window: Option<MaintenanceWindow>,
}

fn account_id(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::not_found(Missing::Account, raw))
}

#[derive(Clone)]
pub struct FleetService {
    core: Arc<Core>,
}

impl FleetService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        FleetService { core }
    }

    /// The periodic snapshot of the agents connected to this process, so
    /// the fleet shows their version and last seen after they disconnect.
    pub async fn snapshot_agents(&self) -> AppResult<()> {
        let now = self.core.now();
        let statuses: Vec<AgentStatus> = self
            .core
            .deps
            .agents
            .connected()
            .into_iter()
            .map(|a| AgentStatus {
                identity: a.agent_id,
                version: a.version,
                capabilities: a.capabilities,
                connected_at: Some(a.connected_at),
                last_seen_at: a.last_heartbeat_at.unwrap_or(now),
                running_jobs: i32::try_from(a.running_jobs).unwrap_or(i32::MAX),
            })
            .collect();
        self.core
            .deps
            .platform
            .fleet
            .save_agent_statuses(&statuses)
            .await
    }

    /// getFleet: planes with their agents, every account's release
    /// settings and flags (byoc deployments' health is on their record),
    /// and the releases.
    pub async fn overview(&self, caller: &str) -> AppResult<FleetOverview> {
        guard(&self.core, "getFleet", caller)?;
        let releases = self.core.deps.platform.fleet.releases().await?;
        Ok(FleetOverview {
            planes: self.plane_views().await?,
            accounts: self.account_fleets(&releases).await?,
            releases,
        })
    }

    async fn plane_views(&self) -> AppResult<Vec<PlaneView>> {
        let fleet = &self.core.deps.platform.fleet;
        let live: BTreeMap<String, ConnectedAgent> = self
            .core
            .deps
            .agents
            .connected()
            .into_iter()
            .map(|a| (a.agent_id.clone(), a))
            .collect();
        let statuses: BTreeMap<String, AgentStatus> = fleet
            .agent_statuses()
            .await?
            .into_iter()
            .map(|s| (s.identity.clone(), s))
            .collect();
        Ok(fleet
            .planes()
            .await?
            .into_iter()
            .map(|plane| PlaneView {
                agents: plane
                    .agents
                    .iter()
                    .map(|a| FleetAgent {
                        identity: a.identity.clone(),
                        revoked: a.is_revoked(),
                        live: live.get(&a.identity).cloned(),
                        status: statuses.get(&a.identity).cloned(),
                    })
                    .collect(),
                plane,
            })
            .collect())
    }

    async fn account_fleets(&self, releases: &[Release]) -> AppResult<Vec<AccountFleet>> {
        let fleet = &self.core.deps.platform.fleet;
        let now = self.core.now();
        let settings: BTreeMap<Uuid, FleetSettings> = fleet
            .fleet_settings()
            .await?
            .into_iter()
            .map(|s| (s.account_id, s))
            .collect();
        let mut flags: BTreeMap<Uuid, Vec<FeatureFlag>> = BTreeMap::new();
        for f in fleet.flags(None).await? {
            flags.entry(f.account_id).or_default().push(f);
        }
        let rows = self
            .core
            .deps
            .tenancy
            .accounts
            .list(None, None, MAX_ACCOUNTS)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let id = row.account.id;
                let s = settings
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| FleetSettings::default_for(id, now));
                AccountFleet {
                    target: s.target(releases).cloned(),
                    in_window_now: s.window.contains(now),
                    flags: flags.remove(&id).unwrap_or_default(),
                    settings: s,
                    workspace_count: row.workspace_count,
                    account: row.account,
                }
            })
            .collect())
    }

    /// createRelease: a new release, not yet on any ring.
    pub async fn create_release(
        &self,
        caller: &str,
        (version, channel, notes): (&str, &str, &str),
    ) -> AppResult<Release> {
        let roles = guard(&self.core, "createRelease", caller)?;
        let release = Release::create(
            self.core.new_id(),
            (version, channel, notes),
            caller,
            self.core.now(),
        )?;
        self.core
            .deps
            .platform
            .fleet
            .insert_release(&release)
            .await?;
        let change = Change {
            target: Some(format!("release {}", release.id)),
            after: Some(json!({ "version": release.version, "channel": release.channel.as_str() })),
            ..Default::default()
        };
        record(&self.core, (caller, &roles), "createRelease", change).await?;
        Ok(release)
    }

    /// promoteRelease: one ring forward (created, canary, general).
    pub async fn promote(&self, caller: &str, id: &str, ring: &str) -> AppResult<Release> {
        let roles = guard(&self.core, "promoteRelease", caller)?;
        let missing = || AppError::not_found(Missing::Object("release"), id);
        let uuid = Uuid::parse_str(id).map_err(|_| missing())?;
        let fleet = &self.core.deps.platform.fleet;
        let mut release = fleet.release(uuid).await?.ok_or_else(missing)?;
        let before = release.ring.as_str();
        release.promote(ReleaseRing::parse(ring)?, self.core.now())?;
        fleet.save_release(&release).await?;
        let change = Change {
            target: Some(format!("release {}", release.id)),
            before: Some(json!({ "ring": before })),
            after: Some(json!({ "ring": release.ring.as_str() })),
            ..Default::default()
        };
        record(&self.core, (caller, &roles), "promoteRelease", change).await?;
        Ok(release)
    }

    async fn current(&self, account: Uuid) -> AppResult<FleetSettings> {
        Ok(self
            .core
            .deps
            .platform
            .fleet
            .fleet_settings()
            .await?
            .into_iter()
            .find(|s| s.account_id == account)
            .unwrap_or_else(|| FleetSettings::default_for(account, self.core.now())))
    }

    /// updateAccountFleetSettings: channel, ring and maintenance window.
    pub async fn update_settings(
        &self,
        caller: &str,
        account: &str,
        change: &SettingsChange,
    ) -> AppResult<FleetSettings> {
        let roles = guard(&self.core, "updateAccountFleetSettings", caller)?;
        let id = account_id(account)?;
        load(&self.core, id).await?;
        let mut s = self.current(id).await?;
        let before = settings_json(&s);
        if let Some(c) = &change.channel {
            s.channel = ReleaseTrack::parse(c)?;
        }
        if let Some(r) = &change.ring {
            s.ring = AccountRing::parse(r)?;
        }
        if let Some(w) = change.window {
            s.window = w.checked()?;
        }
        s.updated_by = caller.to_string();
        s.updated_at = self.core.now();
        self.core
            .deps
            .platform
            .fleet
            .save_fleet_settings(&s)
            .await?;
        let audit = Change {
            account: Some(id),
            target: None,
            before: Some(before),
            after: Some(settings_json(&s)),
        };
        record(
            &self.core,
            (caller, &roles),
            "updateAccountFleetSettings",
            audit,
        )
        .await?;
        Ok(s)
    }

    /// setFeatureFlag: enable or disable a preview feature for an account.
    pub async fn set_flag(
        &self,
        caller: &str,
        account: &str,
        flag: &str,
        enabled: bool,
    ) -> AppResult<FeatureFlag> {
        let roles = guard(&self.core, "setFeatureFlag", caller)?;
        let id = account_id(account)?;
        load(&self.core, id).await?;
        let name = check_flag(flag)?;
        let fleet = &self.core.deps.platform.fleet;
        let before = fleet
            .flags(Some(id))
            .await?
            .into_iter()
            .find(|f| f.flag == name)
            .map(|f| f.enabled);
        let f = FeatureFlag {
            account_id: id,
            flag: name,
            enabled,
            updated_by: caller.to_string(),
            updated_at: self.core.now(),
        };
        fleet.save_flag(&f).await?;
        let change = Change {
            account: Some(id),
            target: Some(format!("flag {}", f.flag)),
            before: Some(json!({ "enabled": before })),
            after: Some(json!({ "enabled": enabled })),
        };
        record(&self.core, (caller, &roles), "setFeatureFlag", change).await?;
        Ok(f)
    }
}

fn settings_json(s: &FleetSettings) -> serde_json::Value {
    json!({
        "channel": s.channel.as_str(),
        "ring": s.ring.as_str(),
        "window": { "day": s.window.day, "start_hour": s.window.start_hour, "hours": s.window.hours },
    })
}
