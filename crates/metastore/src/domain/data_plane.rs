//! Data planes as the control plane sees them: the deployment mode (ADR-002)
//! and the agents connected over the agent stream (agent.proto). Health
//! only - never table data or job SQL (offerings.hybrid.may_leave).

use chrono::{DateTime, Utc};

/// Where the planes run; LAKE_DEPLOYMENT_MODE, default saas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeploymentMode {
    Saas,
    Hybrid,
}

impl DeploymentMode {
    /// The business-spec offering id.
    pub fn as_str(self) -> &'static str {
        match self {
            DeploymentMode::Saas => "saas",
            DeploymentMode::Hybrid => "hybrid",
        }
    }
}

/// One open agent stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedAgent {
    /// CN of the agent's verified client certificate.
    pub agent_id: String,
    pub version: String,
    pub capabilities: Vec<String>,
    pub connected_at: DateTime<Utc>,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
    pub free_slots: u32,
    /// Jobs granted to this stream and not finished yet.
    pub running_jobs: u32,
}
