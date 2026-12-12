//! Compute the customer manages (business-spec compute, ADR-027): engines,
//! kinds, run modes, placements, sizes and states as value objects, the
//! compute entity and its ACL ladder (workspace_objects compute). The rules
//! that decide what may be created live in `rules`, the state machine the
//! scheduler drives in `lifecycle`, an attached compute's connection
//! settings in `connection`.

pub mod connection;
pub mod lifecycle;
pub mod rules;
pub mod values;

use chrono::{DateTime, Utc};
use uuid::Uuid;

pub use values::{
    ComputeKind, ComputeLevel, ComputeSize, ComputeState, Engine, Placement, RunMode,
    compute_change,
};

/// Name of the compute every workspace has (business-spec compute.rules).
pub const DEFAULT_COMPUTE_NAME: &str = "default";

/// The reserved owner of a workspace's default compute: nobody holds
/// IS_OWNER on it, so it cannot be deleted; workspace admins manage it.
pub const DEFAULT_COMPUTE_OWNER: &str = lake_kernel::domain::principal::SYSTEM_PRINCIPAL;

/// One compute of a workspace.
#[derive(Clone, Debug, PartialEq)]
pub struct Compute {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub engine: Engine,
    pub kind: ComputeKind,
    pub run_mode: RunMode,
    pub placement: Placement,
    /// None for attached computes (the tenant sizes its own cluster).
    pub size: Option<ComputeSize>,
    pub max_workers: i32,
    pub auto_stop_minutes: i32,
    pub state: ComputeState,
    pub state_message: Option<String>,
    /// The workspace's default compute.
    pub is_default: bool,
    /// The compute principal of an attached compute (`compute-<id>`).
    pub principal: Option<String>,
    /// The client id an attached compute authenticates with.
    pub client_id: Option<Uuid>,
    pub owner: String,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    /// Last call of an attached compute's principal.
    pub last_heartbeat_at: Option<DateTime<Utc>>,
}

impl Compute {
    /// The principal name of an attached compute: a service principal the
    /// compute owns, unique per compute.
    pub fn principal_name(id: Uuid) -> String {
        format!("compute-{id}")
    }

    /// The default compute of a workspace: a DuckDB job pool, serverless
    /// where the account's mode offers it, else classic.
    pub fn default_for(id: Uuid, workspace_id: Uuid, serverless: bool, now: DateTime<Utc>) -> Self {
        Compute {
            id,
            workspace_id,
            name: DEFAULT_COMPUTE_NAME.to_string(),
            engine: Engine::Duckdb,
            kind: ComputeKind::JobPool,
            run_mode: RunMode::Managed,
            placement: if serverless {
                Placement::Serverless
            } else {
                Placement::Classic
            },
            size: Some(rules::DEFAULT_SIZE),
            max_workers: rules::DEFAULT_COMPUTE_WORKERS,
            auto_stop_minutes: rules::DEFAULT_AUTO_STOP_MINUTES,
            state: ComputeState::Stopped,
            state_message: None,
            is_default: true,
            principal: None,
            client_id: None,
            owner: DEFAULT_COMPUTE_OWNER.to_string(),
            created_at: now,
            created_by: DEFAULT_COMPUTE_OWNER.to_string(),
            last_heartbeat_at: None,
        }
    }

    /// Whether the platform runs this compute's workers.
    pub fn is_managed(&self) -> bool {
        self.run_mode == RunMode::Managed
    }
}

/// A compute with its live counts and the caller's highest level on it.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputeView {
    pub compute: Compute,
    pub running_jobs: i64,
    pub queued_jobs: i64,
    pub caller_level: Option<ComputeLevel>,
}

/// What the caller holds on one compute, as the authorizer answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldCompute {
    pub owner: bool,
    pub manage: bool,
    pub monitor: bool,
    pub can_use: bool,
}

impl HeldCompute {
    /// The top of CAN_USE < CAN_MONITOR < CAN_MANAGE < IS_OWNER.
    pub fn highest(self) -> Option<ComputeLevel> {
        if self.owner {
            Some(ComputeLevel::IsOwner)
        } else if self.manage {
            Some(ComputeLevel::CanManage)
        } else if self.monitor {
            Some(ComputeLevel::CanMonitor)
        } else if self.can_use {
            Some(ComputeLevel::CanUse)
        } else {
            None
        }
    }
}

/// The compute a job runs on, as the agent stream carries it
/// (agent.proto ComputeSpec).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeSpec {
    pub compute_id: Uuid,
    pub engine: Engine,
    pub size: ComputeSize,
}

/// One state change of a compute (system.compute.timeline).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateEvent {
    pub at: DateTime<Utc>,
    pub state: ComputeState,
    pub message: Option<String>,
}

/// One health sample of a compute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HealthSample {
    pub at: DateTime<Utc>,
    pub running: i64,
    pub queued: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_ladder_up() {
        let held = HeldCompute {
            can_use: true,
            monitor: true,
            ..Default::default()
        };
        assert_eq!(held.highest(), Some(ComputeLevel::CanMonitor));
        assert_eq!(HeldCompute::default().highest(), None);
        let owner = HeldCompute {
            owner: true,
            ..Default::default()
        };
        assert_eq!(owner.highest(), Some(ComputeLevel::IsOwner));
    }

    #[test]
    fn default_compute_is_a_managed_duckdb_job_pool_owned_by_nobody() {
        let c = Compute::default_for(Uuid::nil(), Uuid::nil(), true, Utc::now());
        assert_eq!(c.engine, Engine::Duckdb);
        assert_eq!(c.kind, ComputeKind::JobPool);
        assert_eq!(c.placement, Placement::Serverless);
        assert!(c.is_default && c.is_managed());
        assert_eq!(c.owner, "system");
        let classic = Compute::default_for(Uuid::nil(), Uuid::nil(), false, Utc::now());
        assert_eq!(classic.placement, Placement::Classic);
    }
}
