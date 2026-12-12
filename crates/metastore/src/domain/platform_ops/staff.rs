//! Staff roles (platform_operations.staff_roles) and the platform audit
//! log's entries (platform_operations.audit). A staff role confers nothing
//! inside an account; it is answered from configuration, never stored as a
//! tuple.

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::invalid;
use lake_kernel::domain::DomainError;

/// One staff role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StaffRole {
    PlatformAdmin,
    BillingAdmin,
    Support,
    Viewer,
}

impl StaffRole {
    pub const ALL: [StaffRole; 4] = [
        StaffRole::PlatformAdmin,
        StaffRole::BillingAdmin,
        StaffRole::Support,
        StaffRole::Viewer,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            StaffRole::PlatformAdmin => "PLATFORM_ADMIN",
            StaffRole::BillingAdmin => "BILLING_ADMIN",
            StaffRole::Support => "SUPPORT",
            StaffRole::Viewer => "VIEWER",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        StaffRole::ALL
            .into_iter()
            .find(|r| r.as_str() == raw.trim().to_ascii_uppercase())
            .ok_or_else(|| invalid(format!("{raw:?} is not a staff role")))
    }

    /// Whether holding `self` passes a check that names `needed`: a
    /// PLATFORM_ADMIN passes every check, every role passes VIEWER.
    pub fn satisfies(self, needed: StaffRole) -> bool {
        self == needed || self == StaffRole::PlatformAdmin || needed == StaffRole::Viewer
    }

    /// The relation name a declared check evaluates (`can_<role>`).
    pub fn check_relation(self) -> String {
        format!("can_{}", self.as_str().to_ascii_lowercase())
    }
}

/// Who holds which staff role: LAKE_PLATFORM_ADMINS,
/// LAKE_PLATFORM_BILLING_ADMINS, LAKE_PLATFORM_SUPPORT and
/// LAKE_PLATFORM_VIEWERS (comma-separated names).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaffDirectory {
    pub platform_admins: Vec<String>,
    pub billing_admins: Vec<String>,
    pub support: Vec<String>,
    pub viewers: Vec<String>,
}

impl StaffDirectory {
    fn list(&self, role: StaffRole) -> &[String] {
        match role {
            StaffRole::PlatformAdmin => &self.platform_admins,
            StaffRole::BillingAdmin => &self.billing_admins,
            StaffRole::Support => &self.support,
            StaffRole::Viewer => &self.viewers,
        }
    }

    /// The roles `name` holds, in StaffRole::ALL order.
    pub fn roles_of(&self, name: &str) -> Vec<StaffRole> {
        StaffRole::ALL
            .into_iter()
            .filter(|r| self.list(*r).iter().any(|n| n == name))
            .collect()
    }

    /// Whether `name` passes a check that names `needed`.
    pub fn holds(&self, name: &str, needed: StaffRole) -> bool {
        self.roles_of(name).into_iter().any(|r| r.satisfies(needed))
    }

    /// Every staff member with their roles, by name.
    pub fn members(&self) -> Vec<(String, Vec<StaffRole>)> {
        let mut names: Vec<&String> = StaffRole::ALL
            .into_iter()
            .flat_map(|r| self.list(r).iter())
            .collect();
        names.sort();
        names.dedup();
        names
            .into_iter()
            .map(|n| (n.clone(), self.roles_of(n)))
            .collect()
    }
}

/// One entry of the platform audit log: who did what to which account,
/// with the record before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct StaffAction {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    pub actor: String,
    pub roles: Vec<StaffRole>,
    /// The operationId.
    pub action: String,
    pub account_id: Option<Uuid>,
    /// The object acted on when it is not the account (a request, a notice).
    pub target: Option<String>,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_ladder_and_directory() {
        let d = StaffDirectory {
            platform_admins: vec!["root".into()],
            billing_admins: vec!["bill".into()],
            support: vec!["sam".into(), "bill".into()],
            viewers: vec!["vic".into()],
        };
        assert!(d.holds("root", StaffRole::Support));
        assert!(d.holds("bill", StaffRole::Support) && d.holds("bill", StaffRole::BillingAdmin));
        assert!(!d.holds("sam", StaffRole::BillingAdmin));
        assert!(d.holds("vic", StaffRole::Viewer) && !d.holds("vic", StaffRole::Support));
        assert!(!d.holds("eve", StaffRole::Viewer));
        assert_eq!(d.members().len(), 4);
        assert_eq!(StaffRole::parse("support").unwrap(), StaffRole::Support);
        assert_eq!(
            StaffRole::BillingAdmin.check_relation(),
            "can_billing_admin"
        );
    }
}
