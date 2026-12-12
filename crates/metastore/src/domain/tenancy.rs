//! Tenancy (business-spec tenancy, products, compute.engines; ADR-024): an
//! account is one tenant - its status, mode, quotas, products and add-on
//! engines - and the platform's rules on them. Pure: no I/O.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::DeploymentMode;
use lake_kernel::domain::DomainError;

/// business-spec tenancy.account_statuses and, from phase 11,
/// platform_operations.lifecycle.states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountStatus {
    Trial,
    Active,
    Suspended,
    /// Closure confirmed: read-only for the export window.
    Closing,
    /// Past the export window; its data is purged (a stub in this phase).
    Deleted,
}

impl AccountStatus {
    pub const ALL: [AccountStatus; 5] = [
        AccountStatus::Trial,
        AccountStatus::Active,
        AccountStatus::Suspended,
        AccountStatus::Closing,
        AccountStatus::Deleted,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AccountStatus::Trial => "trial",
            AccountStatus::Active => "active",
            AccountStatus::Suspended => "suspended",
            AccountStatus::Closing => "closing",
            AccountStatus::Deleted => "deleted",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        AccountStatus::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| {
                DomainError::Invalid(format!(
                    "status must be trial, active, suspended, closing or deleted (got {raw:?})"
                ))
            })
    }

    /// Whether the account's principals may call at all (closing: reads only).
    pub fn serves_calls(self) -> bool {
        matches!(
            self,
            AccountStatus::Trial | AccountStatus::Active | AccountStatus::Closing
        )
    }
}

/// business-spec products.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Product {
    Lakehouse,
    Ai,
}

impl Product {
    pub const ALL: [Product; 2] = [Product::Lakehouse, Product::Ai];

    pub fn as_str(self) -> &'static str {
        match self {
            Product::Lakehouse => "lakehouse",
            Product::Ai => "ai",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        Product::ALL
            .into_iter()
            .find(|p| p.as_str() == raw)
            .ok_or_else(|| DomainError::Invalid(format!("unknown product {raw:?}")))
    }
}

/// business-spec compute.engines. DuckDB is native and always enabled; the
/// others are add-ons a platform admin enables per account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Engine {
    Duckdb,
    Spark,
    Trino,
}

impl Engine {
    pub const ALL: [Engine; 3] = [Engine::Duckdb, Engine::Spark, Engine::Trino];
    /// The add-ons an account may enable (Account.engines).
    pub const ADD_ONS: [Engine; 2] = [Engine::Spark, Engine::Trino];

    pub fn as_str(self) -> &'static str {
        match self {
            Engine::Duckdb => "duckdb",
            Engine::Spark => "spark",
            Engine::Trino => "trino",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        Engine::ALL
            .into_iter()
            .find(|e| e.as_str() == raw)
            .ok_or_else(|| DomainError::Invalid(format!("unknown engine {raw:?}")))
    }

    /// An add-on engine by name (DuckDB is not one: it is always there).
    pub fn parse_add_on(raw: &str) -> Result<Self, DomainError> {
        let engine = Self::parse(raw)?;
        if engine == Engine::Duckdb {
            return Err(DomainError::Invalid(
                "duckdb is always enabled; engines lists add-ons only (spark, trino)".into(),
            ));
        }
        Ok(engine)
    }
}

/// business-spec tenancy.quotas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quotas {
    pub max_workspaces: i32,
    pub workspace_creations_per_day: i32,
    /// Workers of the account's running managed computes (workspace default
    /// computes excluded); default 64.
    pub max_running_workers: i32,
}

impl Default for Quotas {
    fn default() -> Self {
        Quotas {
            max_workspaces: 10,
            workspace_creations_per_day: 5,
            max_running_workers: 64,
        }
    }
}

impl Quotas {
    /// Quotas of a bootstrap account: generous, as before phase 5.
    pub const BOOTSTRAP: Quotas = Quotas {
        max_workspaces: 1_000_000,
        workspace_creations_per_day: 1_000_000,
        max_running_workers: 64,
    };

    /// These quotas with the given fields replaced; a negative one is invalid.
    pub fn with(self, max: Option<i64>, per_day: Option<i64>) -> Result<Self, DomainError> {
        let check = |name: &str, v: i64| {
            i32::try_from(v)
                .ok()
                .filter(|v| *v >= 0)
                .ok_or_else(|| DomainError::Invalid(format!("quota {name} must be 0 or more")))
        };
        Ok(Quotas {
            max_workspaces: max.map_or(Ok(self.max_workspaces), |v| check("max_workspaces", v))?,
            workspace_creations_per_day: per_day
                .map_or(Ok(self.workspace_creations_per_day), |v| {
                    check("workspace_creations_per_day", v)
                })?,
            max_running_workers: self.max_running_workers,
        })
    }

    /// These quotas with max_running_workers replaced; negative is invalid.
    pub fn with_workers(self, workers: Option<i64>) -> Result<Self, DomainError> {
        let Some(v) = workers else {
            return Ok(self);
        };
        let workers = i32::try_from(v).ok().filter(|v| *v >= 0).ok_or_else(|| {
            DomainError::Invalid("quota max_running_workers must be 0 or more".into())
        })?;
        Ok(Quotas {
            max_running_workers: workers,
            ..self
        })
    }

    /// RESOURCE_EXHAUSTED message when one more workspace is past a quota
    /// (`existing` now, `created_last_day` in the last rolling 24 hours).
    pub fn refuses_workspace(self, existing: i64, created_last_day: i64) -> Option<String> {
        if existing >= i64::from(self.max_workspaces) {
            return Some(format!(
                "RESOURCE_EXHAUSTED: the account has {existing} workspaces, its quota max_workspaces is {}.",
                self.max_workspaces
            ));
        }
        if created_last_day >= i64::from(self.workspace_creations_per_day) {
            return Some(format!(
                "RESOURCE_EXHAUSTED: the account created {created_last_day} workspaces in the last 24 hours, its quota workspace_creations_per_day is {}.",
                self.workspace_creations_per_day
            ));
        }
        None
    }
}

/// What the platform knows of a byoc account's dedicated deployment
/// (offerings.byoc.may_leave: health and usage only).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeploymentState {
    pub release_channel: String,
    pub version: Option<String>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub workspace_count: Option<i64>,
}

/// One tenant (business-spec tenancy).
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: Uuid,
    pub name: String,
    pub display_name: Option<String>,
    pub status: AccountStatus,
    pub suspended_at: Option<DateTime<Utc>>,
    pub mode: DeploymentMode,
    pub region: Option<String>,
    pub first_admin: Option<String>,
    pub quotas: Quotas,
    pub products: Vec<Product>,
    /// Enabled add-on engines (DuckDB is implicit).
    pub engines: Vec<Engine>,
    /// The account's OpenFGA store (None before provisioning, and for a byoc
    /// record on the platform).
    pub fga_store: Option<String>,
    /// Where tokens without a workspace act.
    pub default_workspace_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    /// byoc only, on the platform.
    pub deployment: Option<DeploymentState>,
}

/// Shortest and longest account name (`[a-z0-9-]{3,40}`).
const NAME_LEN: std::ops::RangeInclusive<usize> = 3..=40;

/// Platform-unique account names: lowercase letters, digits and hyphens.
pub fn validate_account_name(name: &str) -> Result<(), DomainError> {
    let ok = NAME_LEN.contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "account name {name:?} must be 3 to 40 lowercase letters, digits or hyphens"
        )))
    }
}

/// Products of a request: at least one, no repeats, in a stable order.
pub fn parse_products(raw: &[String]) -> Result<Vec<Product>, DomainError> {
    let mut out = Vec::with_capacity(raw.len());
    for r in raw {
        out.push(Product::parse(r)?);
    }
    out.sort();
    out.dedup();
    if out.is_empty() {
        return Err(DomainError::Invalid(
            "an account needs at least one product".into(),
        ));
    }
    Ok(out)
}

/// Add-on engines of a request, no repeats, in a stable order.
pub fn parse_engines(raw: &[String]) -> Result<Vec<Engine>, DomainError> {
    let mut out = Vec::with_capacity(raw.len());
    for r in raw {
        out.push(Engine::parse_add_on(r)?);
    }
    out.sort();
    out.dedup();
    Ok(out)
}

impl Account {
    /// Whether the account's principals may call (trial, active, closing).
    pub fn is_active(&self) -> bool {
        self.status.serves_calls()
    }

    /// Closing: read-only for the export window (platform_operations.lifecycle).
    pub fn is_read_only(&self) -> bool {
        self.status == AccountStatus::Closing
    }

    /// Whether `product` is enabled (business-spec product_rules).
    pub fn has_product(&self, product: Product) -> bool {
        self.products.contains(&product)
    }

    /// Engines the account may run: DuckDB always, plus its add-ons.
    pub fn enabled_engines(&self) -> Vec<Engine> {
        let mut out = vec![Engine::Duckdb];
        out.extend(
            self.engines
                .iter()
                .copied()
                .filter(|e| *e != Engine::Duckdb),
        );
        out
    }

    /// Whether `engine` may run in this account (compute.rules).
    pub fn engine_enabled(&self, engine: Engine) -> bool {
        engine == Engine::Duckdb || self.engines.contains(&engine)
    }

    /// Suspend or reactivate; suspended_at follows the status.
    pub fn set_status(&mut self, status: AccountStatus, now: DateTime<Utc>) {
        if self.status == status {
            return;
        }
        self.status = status;
        self.suspended_at = match status {
            AccountStatus::Suspended => Some(now),
            _ => None,
        };
    }
}

/// The id of a bootstrap account by name: UUIDv5 of
/// `noddle-lake:account:<name>` (`dev` gives the phase-1 account id).
pub fn bootstrap_account_id(name: &str) -> Uuid {
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("noddle-lake:account:{name}").as_bytes(),
    )
}

/// The default workspace id of a bootstrap account: the phase-1 id for
/// the `dev` account, otherwise derived from the account id so earlier
/// accounts in the same database never collide.
pub fn bootstrap_workspace_id(account: Uuid) -> Uuid {
    let dev = lake_kernel::domain::Tenant::dev();
    if account == dev.account_id {
        return dev.workspace_id;
    }
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("noddle-lake:workspace:{account}:default").as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names_follow_the_contract() {
        for ok in ["dev", "e2e-0123456789", "a-b-c"] {
            assert!(validate_account_name(ok).is_ok(), "{ok}");
        }
        for bad in ["E2E-Upper", "e2", "e2e_under_score", &"a".repeat(41)] {
            assert!(validate_account_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn quotas_are_non_negative_and_kept_when_absent() {
        let q = Quotas::default().with(Some(3), None).unwrap();
        assert_eq!(q.max_workspaces, 3);
        assert_eq!(q.workspace_creations_per_day, 5);
        assert!(Quotas::default().with(Some(-1), None).is_err());
        assert!(Quotas::default().with(None, Some(-5)).is_err());
        assert!(q.refuses_workspace(3, 0).is_some());
        assert!(q.refuses_workspace(2, 5).is_some());
        assert!(q.refuses_workspace(2, 4).is_none());
    }

    #[test]
    fn products_and_engines_parse() {
        let p = parse_products(&["ai".into(), "lakehouse".into(), "ai".into()]).unwrap();
        assert_eq!(p, vec![Product::Lakehouse, Product::Ai]);
        assert!(parse_products(&[]).is_err());
        assert!(parse_engines(&["duckdb".into()]).is_err());
        assert_eq!(
            parse_engines(&["trino".into()]).unwrap(),
            vec![Engine::Trino]
        );
    }

    #[test]
    fn duckdb_is_always_enabled() {
        let dev = lake_kernel::domain::Tenant::dev();
        assert_eq!(bootstrap_account_id("dev"), dev.account_id);
        assert_eq!(bootstrap_workspace_id(dev.account_id), dev.workspace_id);
        let account = Account {
            id: Uuid::nil(),
            name: "acme".into(),
            display_name: None,
            status: AccountStatus::Active,
            suspended_at: None,
            mode: DeploymentMode::Saas,
            region: None,
            first_admin: None,
            quotas: Quotas::default(),
            products: vec![Product::Lakehouse],
            engines: vec![],
            fga_store: None,
            default_workspace_id: None,
            created_at: Utc::now(),
            deployment: None,
        };
        assert!(account.engine_enabled(Engine::Duckdb));
        assert!(!account.engine_enabled(Engine::Spark));
        assert_eq!(account.enabled_engines(), vec![Engine::Duckdb]);
        assert!(!account.has_product(Product::Ai));
    }
}
