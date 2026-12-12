//! Wire shapes of the fleet operations (getFleet, createRelease,
//! promoteRelease, updateAccountFleetSettings, setFeatureFlag); see dto.rs.

use serde::{Deserialize, Serialize};

use super::dto::ms;
use crate::application::platform::fleet::{AccountFleet, FleetOverview, PlaneView};
use crate::domain::platform_ops::fleet::{FeatureFlag, FleetSettings, MaintenanceWindow, Release};

use super::super::platform::dto::AccountDto;

fn opt_ms(t: Option<chrono::DateTime<chrono::Utc>>) -> Option<i64> {
    t.map(ms)
}

#[derive(Serialize)]
pub struct ReleaseDto {
    pub id: String,
    pub version: String,
    pub channel: &'static str,
    pub ring: &'static str,
    pub notes: String,
    pub created_by: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl From<Release> for ReleaseDto {
    fn from(r: Release) -> Self {
        ReleaseDto {
            id: r.id.to_string(),
            version: r.version,
            channel: r.channel.as_str(),
            ring: r.ring.as_str(),
            notes: r.notes,
            created_by: r.created_by,
            created_at: ms(r.created_at),
            updated_at: ms(r.updated_at),
        }
    }
}

#[derive(Deserialize)]
pub struct CreateReleaseDto {
    pub version: String,
    pub channel: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Deserialize)]
pub struct PromoteReleaseDto {
    pub ring: String,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct WindowDto {
    pub day: Option<u8>,
    pub start_hour: u8,
    pub hours: u8,
}

impl From<WindowDto> for MaintenanceWindow {
    fn from(w: WindowDto) -> Self {
        MaintenanceWindow {
            day: w.day,
            start_hour: w.start_hour,
            hours: w.hours,
        }
    }
}

#[derive(Serialize)]
pub struct FleetSettingsDto {
    pub account_id: String,
    pub release_channel: &'static str,
    pub ring: &'static str,
    pub maintenance_window: WindowDto,
    pub updated_by: String,
    pub updated_at: i64,
}

impl From<FleetSettings> for FleetSettingsDto {
    fn from(s: FleetSettings) -> Self {
        FleetSettingsDto {
            account_id: s.account_id.to_string(),
            release_channel: s.channel.as_str(),
            ring: s.ring.as_str(),
            maintenance_window: WindowDto {
                day: s.window.day,
                start_hour: s.window.start_hour,
                hours: s.window.hours,
            },
            updated_by: s.updated_by,
            updated_at: ms(s.updated_at),
        }
    }
}

#[derive(Deserialize)]
pub struct UpdateFleetSettingsDto {
    pub release_channel: Option<String>,
    pub ring: Option<String>,
    pub maintenance_window: Option<WindowDto>,
}

#[derive(Serialize)]
pub struct FeatureFlagDto {
    pub account_id: String,
    pub flag: String,
    pub enabled: bool,
    pub updated_by: String,
    pub updated_at: i64,
}

impl From<FeatureFlag> for FeatureFlagDto {
    fn from(f: FeatureFlag) -> Self {
        FeatureFlagDto {
            account_id: f.account_id.to_string(),
            flag: f.flag,
            enabled: f.enabled,
            updated_by: f.updated_by,
            updated_at: ms(f.updated_at),
        }
    }
}

#[derive(Deserialize)]
pub struct SetFlagDto {
    pub enabled: bool,
}

#[derive(Serialize)]
pub struct FleetAgentDto {
    pub identity: String,
    pub revoked: bool,
    pub connected: bool,
    pub version: Option<String>,
    pub last_seen_at: Option<i64>,
    pub running_jobs: Option<i64>,
}

#[derive(Serialize)]
pub struct FleetPlaneDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub account_id: Option<String>,
    pub agents: Vec<FleetAgentDto>,
}

impl From<PlaneView> for FleetPlaneDto {
    fn from(p: PlaneView) -> Self {
        FleetPlaneDto {
            id: p.plane.id.to_string(),
            name: p.plane.name,
            kind: p.plane.kind,
            account_id: p.plane.account_id.map(|u| u.to_string()),
            agents: p
                .agents
                .into_iter()
                .map(|a| {
                    let live_seen = a.live.as_ref().and_then(|l| l.last_heartbeat_at);
                    let stored_seen = a.status.as_ref().map(|s| s.last_seen_at);
                    FleetAgentDto {
                        identity: a.identity,
                        revoked: a.revoked,
                        connected: a.live.is_some(),
                        version: a
                            .live
                            .as_ref()
                            .map(|l| l.version.clone())
                            .or_else(|| a.status.as_ref().map(|s| s.version.clone())),
                        last_seen_at: opt_ms(live_seen.max(stored_seen)),
                        running_jobs: a
                            .live
                            .as_ref()
                            .map(|l| i64::from(l.running_jobs))
                            .or_else(|| a.status.as_ref().map(|s| i64::from(s.running_jobs))),
                    }
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
pub struct FleetAccountDto {
    pub account: AccountDto,
    pub settings: FleetSettingsDto,
    pub target_release: Option<ReleaseDto>,
    pub in_window_now: bool,
    pub feature_flags: Vec<FeatureFlagDto>,
}

impl From<AccountFleet> for FleetAccountDto {
    fn from(a: AccountFleet) -> Self {
        FleetAccountDto {
            account: crate::application::tenancy::AccountView {
                workspace_count: a.workspace_count,
                usage: None,
                account: a.account,
            }
            .into(),
            settings: a.settings.into(),
            target_release: a.target.map(Into::into),
            in_window_now: a.in_window_now,
            feature_flags: a.flags.into_iter().map(Into::into).collect(),
        }
    }
}

/// Fleet.
#[derive(Serialize)]
pub struct FleetDto {
    pub data_planes: Vec<FleetPlaneDto>,
    pub accounts: Vec<FleetAccountDto>,
    pub releases: Vec<ReleaseDto>,
}

impl From<FleetOverview> for FleetDto {
    fn from(f: FleetOverview) -> Self {
        FleetDto {
            data_planes: f.planes.into_iter().map(Into::into).collect(),
            accounts: f.accounts.into_iter().map(Into::into).collect(),
            releases: f.releases.into_iter().map(Into::into).collect(),
        }
    }
}
