//! What may be created or changed (business-spec compute.rules): kinds the
//! engine supports, run modes, placements, the account's enabled engines,
//! compute policies and the worker quota. Pure: the account's profile and
//! the current worker count come in as values.

use super::values::{is_add_on, kinds, run_modes};
use super::{ComputeKind, ComputeSize, Engine, Placement, RunMode};
use crate::domain::{Account, DeploymentMode};

/// Size of a managed compute created without one.
pub const DEFAULT_SIZE: ComputeSize = ComputeSize::XSmall;
/// max_workers of a new compute without one (CreateCompute default).
pub const DEFAULT_MAX_WORKERS: i32 = 1;
/// auto_stop_minutes of a new compute without one (CreateCompute default).
pub const DEFAULT_AUTO_STOP_MINUTES: i32 = 30;
/// max_workers of a workspace's default compute: it also runs the
/// platform's own jobs for the workspace (mart copies, OLTP syncs).
pub const DEFAULT_COMPUTE_WORKERS: i32 = 8;
/// The account's total concurrent workers when its record names no quota.
pub const DEFAULT_WORKER_QUOTA: i64 = 64;
/// Longest compute name.
pub const MAX_NAME_LEN: usize = 100;

/// Serverless is not offered in hybrid: the data would leave the
/// customer's account (compute.placements.serverless).
pub fn offers_serverless(mode: DeploymentMode) -> bool {
    mode != DeploymentMode::Hybrid
}

/// What the account record says about compute: its mode, the add-on
/// engines a platform admin enabled, and the worker quota.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountCompute {
    pub mode: DeploymentMode,
    /// Enabled add-ons (DuckDB is always enabled and never listed).
    pub add_ons: Vec<Engine>,
    /// Most workers the account's managed computes may run at once.
    pub worker_quota: i64,
}

impl AccountCompute {
    /// The compute view of an account record (its engine gate:
    /// Account::engine_enabled).
    pub fn of(account: &Account) -> Self {
        AccountCompute {
            mode: account.mode,
            add_ons: Engine::ALL
                .into_iter()
                .filter(|e| is_add_on(*e) && account.engine_enabled(*e))
                .collect(),
            worker_quota: i64::from(account.quotas.max_running_workers),
        }
    }

    /// DuckDB always; an add-on only when enabled for the account.
    pub fn enables(&self, engine: Engine) -> bool {
        !is_add_on(engine) || self.add_ons.contains(&engine)
    }

    /// The engines listEngines shows, in catalog order.
    pub fn engines(&self) -> Vec<Engine> {
        Engine::ALL
            .into_iter()
            .filter(|e| self.enables(*e))
            .collect()
    }
}

/// Account compute policies (allowed sizes, max_workers, serverless,
/// members may create). One built-in policy until policies get an API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputePolicy {
    pub allowed_sizes: Vec<ComputeSize>,
    pub max_workers: i32,
    pub serverless_allowed: bool,
    pub members_may_create: bool,
}

impl Default for ComputePolicy {
    fn default() -> Self {
        ComputePolicy {
            allowed_sizes: ComputeSize::ALL.to_vec(),
            max_workers: 16,
            serverless_allowed: true,
            members_may_create: true,
        }
    }
}

/// Why a request is refused; the application maps each to its error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// INVALID_PARAMETER_VALUE.
    Invalid(String),
    /// PERMISSION_DENIED: the engine is not enabled for the account.
    EngineDisabled(Engine),
    /// FAILED_PRECONDITION (ADR-028).
    NotAvailable(String),
    /// RESOURCE_EXHAUSTED: past the account's worker quota.
    Quota(String),
}

/// A createCompute request, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeRequest {
    pub name: String,
    pub engine: Engine,
    pub kind: ComputeKind,
    pub run_mode: RunMode,
    pub placement: Placement,
    pub size: Option<ComputeSize>,
    pub max_workers: Option<i32>,
    pub auto_stop_minutes: Option<i32>,
}

/// What a valid request becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeShape {
    pub size: Option<ComputeSize>,
    pub max_workers: i32,
    pub auto_stop_minutes: i32,
}

fn invalid(msg: impl Into<String>) -> Refusal {
    Refusal::Invalid(format!("INVALID_PARAMETER_VALUE: {}", msg.into()))
}

/// 1 to 100 letters, digits, spaces, `-`, `_` or `.`; `default` is the
/// workspace's default compute.
pub fn check_name(name: &str) -> Result<(), Refusal> {
    let ok_chars = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    if name.is_empty() || name.len() > MAX_NAME_LEN || !ok_chars || name.trim() != name {
        return Err(invalid(format!(
            "compute name {name:?} must be 1 to {MAX_NAME_LEN} letters, digits, spaces, '-', '_' or '.'"
        )));
    }
    if name.eq_ignore_ascii_case(super::DEFAULT_COMPUTE_NAME) {
        return Err(invalid(
            "the name default is the workspace's default compute",
        ));
    }
    Ok(())
}

/// Engine, kind, run mode and placement fit together (no account needed).
fn check_shape(r: &ComputeRequest, mode: DeploymentMode) -> Result<(), Refusal> {
    if !kinds(r.engine).contains(&r.kind) {
        return Err(invalid(format!(
            "{} does not run {} computes",
            r.engine.as_str(),
            r.kind.as_str()
        )));
    }
    if !run_modes(r.engine).contains(&r.run_mode) {
        return Err(invalid(format!(
            "{} runs {} only",
            r.engine.as_str(),
            RunMode::Managed.as_str()
        )));
    }
    if r.placement == Placement::Serverless {
        if r.engine != Engine::Duckdb || r.run_mode != RunMode::Managed {
            return Err(invalid("serverless runs managed DuckDB computes only"));
        }
        if !offers_serverless(mode) {
            return Err(invalid("serverless is not offered for hybrid accounts"));
        }
    }
    Ok(())
}

/// Sizes, max_workers and auto-stop within the policy; defaults applied.
fn shape(r: &ComputeRequest, policy: &ComputePolicy) -> Result<ComputeShape, Refusal> {
    if r.run_mode == RunMode::Attached {
        if r.size.is_some() {
            return Err(invalid("an attached compute has no size"));
        }
        return Ok(ComputeShape {
            size: None,
            max_workers: 1,
            auto_stop_minutes: 0,
        });
    }
    let size = r.size.unwrap_or(DEFAULT_SIZE);
    let max_workers = r.max_workers.unwrap_or(DEFAULT_MAX_WORKERS);
    let auto_stop_minutes = r.auto_stop_minutes.unwrap_or(DEFAULT_AUTO_STOP_MINUTES);
    check_limits(policy, Some(size), max_workers, auto_stop_minutes)?;
    if r.placement == Placement::Serverless && !policy.serverless_allowed {
        return Err(invalid(
            "the account's compute policy does not allow serverless",
        ));
    }
    Ok(ComputeShape {
        size: Some(size),
        max_workers,
        auto_stop_minutes,
    })
}

/// A size, max_workers and auto_stop_minutes the policy allows.
pub fn check_limits(
    policy: &ComputePolicy,
    size: Option<ComputeSize>,
    max_workers: i32,
    auto_stop_minutes: i32,
) -> Result<(), Refusal> {
    if let Some(size) = size
        && !policy.allowed_sizes.contains(&size)
    {
        return Err(invalid(format!(
            "size {} is not allowed by the account's compute policy",
            size.as_str()
        )));
    }
    if max_workers < 1 || max_workers > policy.max_workers {
        return Err(invalid(format!(
            "max_workers must be between 1 and {} (account compute policy)",
            policy.max_workers
        )));
    }
    if auto_stop_minutes < 0 {
        return Err(invalid("auto_stop_minutes must be 0 or more"));
    }
    Ok(())
}

/// The account's engine gate (PERMISSION_DENIED) and ADR-028's refusal of
/// managed add-on engines (FAILED_PRECONDITION).
pub fn check_engine(
    engine: Engine,
    run_mode: RunMode,
    account: &AccountCompute,
) -> Result<(), Refusal> {
    if !account.enables(engine) {
        return Err(Refusal::EngineDisabled(engine));
    }
    if is_add_on(engine) && run_mode == RunMode::Managed {
        return Err(Refusal::NotAvailable(format!(
            "FAILED_PRECONDITION: managed {} is not available yet",
            engine.as_str()
        )));
    }
    Ok(())
}

/// Adding `added` workers to the account's `current` stays within its quota.
pub fn check_quota(account: &AccountCompute, current: i64, added: i64) -> Result<(), Refusal> {
    if added > 0 && current + added > account.worker_quota {
        return Err(Refusal::Quota(format!(
            "RESOURCE_EXHAUSTED: the account's computes may run at most {} workers at once ({current} configured)",
            account.worker_quota
        )));
    }
    Ok(())
}

/// Every rule a new compute passes, in the order the errors are reported:
/// shape (INVALID_PARAMETER_VALUE), engine gate (PERMISSION_DENIED),
/// ADR-028 (FAILED_PRECONDITION), policy (INVALID_PARAMETER_VALUE).
/// The quota is checked by the caller, which knows the current count.
pub fn validate(
    r: &ComputeRequest,
    account: &AccountCompute,
    policy: &ComputePolicy,
) -> Result<ComputeShape, Refusal> {
    check_name(&r.name)?;
    check_shape(r, account.mode)?;
    check_engine(r.engine, r.run_mode, account)?;
    shape(r, policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(mode: DeploymentMode, add_ons: &[Engine]) -> AccountCompute {
        AccountCompute {
            mode,
            add_ons: add_ons.to_vec(),
            worker_quota: 10,
        }
    }

    fn request(engine: Engine, kind: ComputeKind, run_mode: RunMode) -> ComputeRequest {
        ComputeRequest {
            name: "etl".into(),
            engine,
            kind,
            run_mode,
            placement: Placement::Classic,
            size: None,
            max_workers: None,
            auto_stop_minutes: None,
        }
    }

    fn check(r: &ComputeRequest, a: &AccountCompute) -> Result<ComputeShape, Refusal> {
        validate(r, a, &ComputePolicy::default())
    }

    // covers("AC-COMP-04")
    #[test]
    fn add_on_engines_need_the_account_add_on() {
        let saas = account(DeploymentMode::Saas, &[]);
        let spark = request(Engine::Spark, ComputeKind::JobPool, RunMode::Attached);
        assert_eq!(
            check(&spark, &saas),
            Err(Refusal::EngineDisabled(Engine::Spark))
        );
        let enabled = account(DeploymentMode::Saas, &[Engine::Spark]);
        assert!(check(&spark, &enabled).is_ok());
        let warehouse = request(Engine::Spark, ComputeKind::SqlWarehouse, RunMode::Attached);
        assert!(matches!(
            check(&warehouse, &enabled),
            Err(Refusal::Invalid(_))
        ));
        let trino_pool = request(Engine::Trino, ComputeKind::JobPool, RunMode::Attached);
        assert!(matches!(
            check(&trino_pool, &saas),
            Err(Refusal::Invalid(_))
        ));
    }

    #[test]
    fn managed_add_ons_are_not_available_yet() {
        let enabled = account(DeploymentMode::Saas, &[Engine::Trino]);
        let managed = request(Engine::Trino, ComputeKind::SqlWarehouse, RunMode::Managed);
        let Err(Refusal::NotAvailable(msg)) = check(&managed, &enabled) else {
            panic!("managed trino must be refused");
        };
        assert!(msg.contains("managed trino is not available yet"));
    }

    // covers("AC-COMP-02")
    #[test]
    fn serverless_is_duckdb_only_and_not_in_hybrid() {
        let mut r = request(Engine::Duckdb, ComputeKind::JobPool, RunMode::Managed);
        r.placement = Placement::Serverless;
        assert!(check(&r, &account(DeploymentMode::Saas, &[])).is_ok());
        assert!(check(&r, &account(DeploymentMode::Byoc, &[])).is_ok());
        assert!(matches!(
            check(&r, &account(DeploymentMode::Hybrid, &[])),
            Err(Refusal::Invalid(_))
        ));
        let mut spark = request(Engine::Spark, ComputeKind::JobPool, RunMode::Attached);
        spark.placement = Placement::Serverless;
        let all = account(DeploymentMode::Saas, &[Engine::Spark]);
        assert!(matches!(check(&spark, &all), Err(Refusal::Invalid(_))));
    }

    // covers("AC-COMP-02")
    #[test]
    fn policy_and_quota_bound_sizes_and_workers() {
        let saas = account(DeploymentMode::Saas, &[]);
        let mut r = request(Engine::Duckdb, ComputeKind::JobPool, RunMode::Managed);
        let shape = check(&r, &saas).unwrap();
        assert_eq!(shape.size, Some(DEFAULT_SIZE));
        assert_eq!((shape.max_workers, shape.auto_stop_minutes), (1, 30));
        r.max_workers = Some(17);
        assert!(matches!(check(&r, &saas), Err(Refusal::Invalid(_))));
        r.max_workers = Some(0);
        assert!(matches!(check(&r, &saas), Err(Refusal::Invalid(_))));
        let narrow = ComputePolicy {
            allowed_sizes: vec![ComputeSize::Small],
            ..Default::default()
        };
        r.max_workers = None;
        r.size = Some(ComputeSize::Large);
        assert!(matches!(
            validate(&r, &saas, &narrow),
            Err(Refusal::Invalid(_))
        ));
        assert!(check_quota(&saas, 8, 2).is_ok());
        assert!(matches!(check_quota(&saas, 8, 3), Err(Refusal::Quota(_))));
        assert!(
            check_quota(&saas, 20, -1).is_ok(),
            "shrinking is always allowed"
        );
    }

    #[test]
    fn attached_computes_have_no_size_and_duckdb_is_never_attached() {
        let all = account(DeploymentMode::Hybrid, &[Engine::Spark, Engine::Trino]);
        let duck = request(Engine::Duckdb, ComputeKind::JobPool, RunMode::Attached);
        assert!(matches!(check(&duck, &all), Err(Refusal::Invalid(_))));
        let mut spark = request(Engine::Spark, ComputeKind::JobPool, RunMode::Attached);
        assert_eq!(check(&spark, &all).unwrap().size, None);
        spark.size = Some(ComputeSize::Small);
        assert!(matches!(check(&spark, &all), Err(Refusal::Invalid(_))));
    }

    #[test]
    fn names_are_checked() {
        assert!(check_name("etl pool-1").is_ok());
        for bad in ["", " x", "a/b", "Default", &"x".repeat(101)] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
