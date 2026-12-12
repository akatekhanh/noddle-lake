//! Wire shapes of the tenancy operations (openapi Account, CreateAccount,
//! AccountQuotas, DataPlane, DeploymentReport).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::application::accounts::{AccountChange, NewAccount, QuotaChange};
use crate::application::tenancy::data_planes::PlaneView;
use crate::application::tenancy::{AccountView, Usage};
use crate::ports::HealthReport;

#[derive(Serialize, Deserialize, Default, Clone, Copy)]
pub struct QuotasDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_workspaces: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_creations_per_day: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_running_workers: Option<i64>,
}

impl From<QuotasDto> for QuotaChange {
    fn from(q: QuotasDto) -> Self {
        QuotaChange {
            max_workspaces: q.max_workspaces,
            workspace_creations_per_day: q.workspace_creations_per_day,
            max_running_workers: q.max_running_workers,
        }
    }
}

#[derive(Serialize)]
pub struct DeploymentDto {
    pub release_channel: String,
    pub version: Option<String>,
    pub last_seen_at: Option<i64>,
}

#[derive(Serialize)]
pub struct UsageDto {
    pub workspaces: i64,
    pub workspaces_created_last_24h: i64,
    pub running_workers: i64,
}

impl From<Usage> for UsageDto {
    fn from(u: Usage) -> Self {
        UsageDto {
            workspaces: u.workspaces,
            workspaces_created_last_24h: u.workspaces_created_last_24h,
            running_workers: u.running_workers,
        }
    }
}

/// openapi Account (plus `deployment_token` once, CreatedAccount).
#[derive(Serialize)]
pub struct AccountDto {
    pub id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub status: &'static str,
    pub deployment_mode: &'static str,
    pub region: Option<String>,
    pub workspace_count: i64,
    pub deployment: Option<DeploymentDto>,
    pub created_at: i64,
    pub suspended_at: Option<i64>,
    pub first_admin: String,
    pub quotas: QuotasDto,
    pub products: Vec<&'static str>,
    pub engines: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deployment_token: Option<String>,
}

impl From<AccountView> for AccountDto {
    fn from(v: AccountView) -> Self {
        let a = v.account;
        AccountDto {
            id: a.id.to_string(),
            name: a.name,
            display_name: a.display_name,
            status: a.status.as_str(),
            deployment_mode: a.mode.as_str(),
            region: a.region,
            workspace_count: v.workspace_count,
            deployment: a.deployment.map(|d| DeploymentDto {
                release_channel: d.release_channel,
                version: d.version,
                last_seen_at: d.last_seen_at.map(|t| t.timestamp_millis()),
            }),
            created_at: a.created_at.timestamp_millis(),
            suspended_at: a.suspended_at.map(|t| t.timestamp_millis()),
            first_admin: a.first_admin.unwrap_or_default(),
            quotas: QuotasDto {
                max_workspaces: Some(i64::from(a.quotas.max_workspaces)),
                workspace_creations_per_day: Some(i64::from(a.quotas.workspace_creations_per_day)),
                max_running_workers: Some(i64::from(a.quotas.max_running_workers)),
            },
            products: a.products.iter().map(|p| p.as_str()).collect(),
            engines: a.engines.iter().map(|e| e.as_str()).collect(),
            usage: v.usage.map(Into::into),
            deployment_token: None,
        }
    }
}

#[derive(Serialize)]
pub struct AccountsPage {
    pub accounts: Vec<AccountDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Deserialize)]
pub struct ListAccountsQuery {
    pub status: Option<String>,
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateAccountDto {
    pub name: String,
    pub display_name: Option<String>,
    pub region: Option<String>,
    pub deployment_mode: Option<String>,
    pub first_admin: String,
    pub quotas: Option<QuotasDto>,
    pub products: Option<Vec<String>>,
    pub engines: Option<Vec<String>>,
}

impl From<CreateAccountDto> for NewAccount {
    fn from(b: CreateAccountDto) -> Self {
        NewAccount {
            name: b.name,
            display_name: b.display_name,
            region: b.region,
            deployment_mode: b.deployment_mode,
            first_admin: b.first_admin,
            quotas: b.quotas.map(Into::into),
            products: b.products,
            engines: b.engines,
        }
    }
}

#[derive(Deserialize)]
pub struct UpdateAccountDto {
    pub display_name: Option<String>,
    pub status: Option<String>,
    pub quotas: Option<QuotasDto>,
    pub products: Option<Vec<String>>,
    pub engines: Option<Vec<String>>,
}

impl From<UpdateAccountDto> for AccountChange {
    fn from(b: UpdateAccountDto) -> Self {
        AccountChange {
            display_name: b.display_name,
            status: b.status,
            quotas: b.quotas.map(Into::into),
            products: b.products,
            engines: b.engines,
        }
    }
}

#[derive(Serialize)]
pub struct PlatformPrincipalDto {
    pub name: String,
    pub platform_admin: bool,
    /// Phase 11 staff roles (draft: getPlatformPrincipal).
    pub roles: Vec<&'static str>,
}

#[derive(Deserialize)]
pub struct DeploymentReportDto {
    pub version: String,
    pub healthy: bool,
    pub workspace_count: Option<i64>,
    pub connected_agents: Option<i64>,
    pub usage: Option<serde_json::Map<String, Value>>,
}

impl From<DeploymentReportDto> for HealthReport {
    fn from(b: DeploymentReportDto) -> Self {
        HealthReport {
            version: b.version,
            healthy: b.healthy,
            workspace_count: b.workspace_count,
            connected_agents: b.connected_agents,
            usage: b.usage.map(Value::Object),
        }
    }
}

#[derive(Serialize)]
pub struct RegisteredAgentDto {
    pub identity: String,
    pub revoked: bool,
    pub connected: bool,
    pub last_heartbeat_at: Option<i64>,
}

/// openapi DataPlane.
#[derive(Serialize)]
pub struct DataPlaneDto {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub gateway_url: Option<String>,
    pub ai_gateway_url: Option<String>,
    pub agents: Vec<RegisteredAgentDto>,
}

impl From<PlaneView> for DataPlaneDto {
    fn from(p: PlaneView) -> Self {
        DataPlaneDto {
            id: p.id.to_string(),
            name: p.name,
            kind: p.kind.as_str(),
            gateway_url: p.urls.gateway_url,
            ai_gateway_url: p.urls.ai_gateway_url,
            agents: p
                .agents
                .into_iter()
                .map(|a| RegisteredAgentDto {
                    identity: a.identity,
                    revoked: a.revoked,
                    connected: a.connected,
                    last_heartbeat_at: a.last_heartbeat_at.map(|t| t.timestamp_millis()),
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
pub struct DataPlanesList {
    pub data_planes: Vec<DataPlaneDto>,
}

#[derive(Deserialize)]
pub struct RegisterDataPlaneDto {
    pub name: String,
    pub agent_identity: String,
    /// Phase 10: the plane's own gateway URLs (openapi DataPlane).
    #[serde(default)]
    pub gateway_url: Option<String>,
    #[serde(default)]
    pub ai_gateway_url: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct UpdateAgentsDto {
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub revoke: Vec<String>,
}
