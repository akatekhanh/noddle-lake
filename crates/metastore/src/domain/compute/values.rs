//! The value objects of business-spec compute: engines, kinds, run modes,
//! placements, sizes, states and the compute ACL ladder.

use lake_kernel::domain::DomainError;

fn unknown(what: &str, raw: &str) -> DomainError {
    DomainError::Invalid(format!("unknown {what} {raw:?}"))
}

pub use crate::domain::tenancy::Engine;

/// `native` (every account) or `add_on` (enabled per account).
pub fn tier(engine: Engine) -> &'static str {
    if is_add_on(engine) {
        "add_on"
    } else {
        "native"
    }
}

/// Spark and Trino are add-ons a platform admin enables per account.
pub fn is_add_on(engine: Engine) -> bool {
    engine != Engine::Duckdb
}

/// compute.engines.<engine>.kinds.
pub fn kinds(engine: Engine) -> &'static [ComputeKind] {
    match engine {
        Engine::Duckdb => &[ComputeKind::JobPool, ComputeKind::SqlWarehouse],
        Engine::Spark => &[ComputeKind::JobPool],
        Engine::Trino => &[ComputeKind::SqlWarehouse],
    }
}

/// compute.engines.<engine>.runs.
pub fn run_modes(engine: Engine) -> &'static [RunMode] {
    match engine {
        Engine::Duckdb => &[RunMode::Managed],
        Engine::Spark | Engine::Trino => &[RunMode::Managed, RunMode::Attached],
    }
}

/// Engines that do not enforce row filters and column masks read
/// protected tables only through marts.
pub fn enforces_policies(engine: Engine) -> bool {
    engine == Engine::Duckdb
}

/// compute.kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeKind {
    JobPool,
    SqlWarehouse,
}

impl ComputeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ComputeKind::JobPool => "job_pool",
            ComputeKind::SqlWarehouse => "sql_warehouse",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        [ComputeKind::JobPool, ComputeKind::SqlWarehouse]
            .into_iter()
            .find(|k| k.as_str() == raw)
            .ok_or_else(|| unknown("compute kind", raw))
    }
}

/// compute.run_modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    Managed,
    Attached,
}

impl RunMode {
    pub fn as_str(self) -> &'static str {
        match self {
            RunMode::Managed => "managed",
            RunMode::Attached => "attached",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        [RunMode::Managed, RunMode::Attached]
            .into_iter()
            .find(|m| m.as_str() == raw)
            .ok_or_else(|| unknown("run mode", raw))
    }
}

/// compute.placements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Classic,
    Serverless,
}

impl Placement {
    pub fn as_str(self) -> &'static str {
        match self {
            Placement::Classic => "classic",
            Placement::Serverless => "serverless",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        [Placement::Classic, Placement::Serverless]
            .into_iter()
            .find(|p| p.as_str() == raw)
            .ok_or_else(|| unknown("placement", raw))
    }
}

/// compute.sizes: one worker's limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ComputeSize {
    XxSmall,
    XSmall,
    Small,
    Medium,
    Large,
}

impl ComputeSize {
    pub const ALL: [ComputeSize; 5] = [
        ComputeSize::XxSmall,
        ComputeSize::XSmall,
        ComputeSize::Small,
        ComputeSize::Medium,
        ComputeSize::Large,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ComputeSize::XxSmall => "2X-Small",
            ComputeSize::XSmall => "X-Small",
            ComputeSize::Small => "Small",
            ComputeSize::Medium => "Medium",
            ComputeSize::Large => "Large",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        ComputeSize::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| unknown("compute size", raw))
    }

    /// DuckDB threads of one worker.
    pub fn threads(self) -> u32 {
        match self {
            ComputeSize::XxSmall => 2,
            ComputeSize::XSmall => 4,
            ComputeSize::Small => 8,
            ComputeSize::Medium => 16,
            ComputeSize::Large => 32,
        }
    }

    /// DuckDB memory_limit of one worker, in GB.
    pub fn memory_gb(self) -> u32 {
        self.threads() * 2
    }
}

/// compute.states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Error,
}

impl ComputeState {
    pub const ALL: [ComputeState; 5] = [
        ComputeState::Stopped,
        ComputeState::Starting,
        ComputeState::Running,
        ComputeState::Stopping,
        ComputeState::Error,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ComputeState::Stopped => "stopped",
            ComputeState::Starting => "starting",
            ComputeState::Running => "running",
            ComputeState::Stopping => "stopping",
            ComputeState::Error => "error",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        ComputeState::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| unknown("compute state", raw))
    }
}

/// workspace_objects compute ladder; each level includes the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ComputeLevel {
    CanUse,
    CanMonitor,
    CanManage,
    IsOwner,
}

impl ComputeLevel {
    pub const ALL: [ComputeLevel; 4] = [
        ComputeLevel::CanUse,
        ComputeLevel::CanMonitor,
        ComputeLevel::CanManage,
        ComputeLevel::IsOwner,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ComputeLevel::CanUse => "CAN_USE",
            ComputeLevel::CanMonitor => "CAN_MONITOR",
            ComputeLevel::CanManage => "CAN_MANAGE",
            ComputeLevel::IsOwner => "IS_OWNER",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().replace(' ', "_").to_ascii_uppercase();
        ComputeLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::UnknownAclLevel(raw.to_string()))
    }

    /// Relation a grant of this level writes; IS_OWNER is ownership, not a grant.
    pub fn grant_relation(self) -> Result<String, DomainError> {
        match self {
            ComputeLevel::IsOwner => Err(DomainError::Invalid(
                "IS_OWNER is set by ownership transfer, not granted".into(),
            )),
            l => Ok(format!("g_{}", l.name().to_ascii_lowercase())),
        }
    }

    /// The can_* relation of authz/model.fga (compute).
    pub fn check_relation(self) -> String {
        match self {
            ComputeLevel::IsOwner => "can_own".into(),
            l => l.name().to_ascii_lowercase(),
        }
    }
}

/// Parse one ACL change of a compute; IS_OWNER is refused (400).
pub fn compute_change(
    principal: &str,
    add: &[String],
    remove: &[String],
) -> Result<lake_kernel::domain::PermissionsChange<ComputeLevel>, DomainError> {
    lake_kernel::domain::PermissionsChange::parse_with(principal, add, remove, |s| {
        let l = ComputeLevel::parse(s)?;
        l.grant_relation()?;
        Ok(l)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        for e in Engine::ALL {
            assert_eq!(Engine::parse(e.as_str()).unwrap(), e);
        }
        for s in ComputeSize::ALL {
            assert_eq!(ComputeSize::parse(s.as_str()).unwrap(), s);
        }
        for s in ComputeState::ALL {
            assert_eq!(ComputeState::parse(s.as_str()).unwrap(), s);
        }
        assert!(Engine::parse("flink").is_err());
        assert!(ComputeSize::parse("Huge").is_err());
    }

    #[test]
    fn sizes_follow_the_business_spec() {
        let limits: Vec<(u32, u32)> = ComputeSize::ALL
            .iter()
            .map(|s| (s.threads(), s.memory_gb()))
            .collect();
        assert_eq!(limits, vec![(2, 4), (4, 8), (8, 16), (16, 32), (32, 64)]);
    }

    #[test]
    fn engines_follow_the_business_spec() {
        assert_eq!(
            kinds(Engine::Spark),
            &[ComputeKind::JobPool],
            "spark runs job pools only"
        );
        assert_eq!(kinds(Engine::Trino), &[ComputeKind::SqlWarehouse]);
        assert_eq!(run_modes(Engine::Duckdb), &[RunMode::Managed]);
        assert!(enforces_policies(Engine::Duckdb) && !enforces_policies(Engine::Trino));
        assert_eq!(tier(Engine::Duckdb), "native");
        assert_eq!(tier(Engine::Spark), "add_on");
    }

    #[test]
    fn levels_map_to_model_relations() {
        assert_eq!(
            ComputeLevel::CanMonitor.grant_relation().unwrap(),
            "g_can_monitor"
        );
        assert_eq!(ComputeLevel::CanUse.check_relation(), "can_use");
        assert_eq!(ComputeLevel::IsOwner.check_relation(), "can_own");
        assert!(compute_change("bob", &["IS_OWNER".into()], &[]).is_err());
        assert!(compute_change("bob", &["can_monitor".into()], &[]).is_ok());
    }
}
