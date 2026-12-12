//! The account_admin role of an identity (business-spec actors.account_admin,
//! identity_objects; AC-ID-03). A user, service principal or group holds it;
//! a group's members hold it through the group. Rows are the source of truth
//! (migration 0023); the `account#admin` tuple follows them through the
//! outbox.

use lake_kernel::domain::DomainError;
use lake_kernel::domain::tuple::{group_members, user};
use uuid::Uuid;

/// The SCIM spelling of the role (`roles: [{value: account_admin}]`).
pub const ACCOUNT_ADMIN_ROLE: &str = "account_admin";

/// What kind of identity holds the role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdminKind {
    User,
    ServicePrincipal,
    Group,
}

impl AdminKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AdminKind::User => "user",
            AdminKind::ServicePrincipal => "service_principal",
            AdminKind::Group => "group",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "user" => Ok(AdminKind::User),
            "service_principal" => Ok(AdminKind::ServicePrincipal),
            "group" => Ok(AdminKind::Group),
            other => Err(DomainError::Invalid(format!(
                "{other} is not a kind of identity"
            ))),
        }
    }
}

/// One holder of account_admin. `principal` is the user name, the service
/// principal's application id, or the group's id (a group can be renamed).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AccountAdmin {
    pub kind: AdminKind,
    pub principal: String,
}

impl AccountAdmin {
    pub fn user(name: &str) -> Self {
        AccountAdmin {
            kind: AdminKind::User,
            principal: name.to_string(),
        }
    }

    pub fn service_principal(application_id: Uuid) -> Self {
        AccountAdmin {
            kind: AdminKind::ServicePrincipal,
            principal: application_id.to_string(),
        }
    }

    pub fn group(id: Uuid) -> Self {
        AccountAdmin {
            kind: AdminKind::Group,
            principal: id.to_string(),
        }
    }

    /// The subject of its `account#admin` tuple: a user or service
    /// principal is a `user:`, a group its members.
    pub fn subject(&self) -> Result<String, DomainError> {
        match self.kind {
            AdminKind::User | AdminKind::ServicePrincipal => Ok(user(&self.principal)),
            AdminKind::Group => Uuid::parse_str(&self.principal)
                .map(group_members)
                .map_err(|_| DomainError::Invalid(format!("{} is not a group id", self.principal))),
        }
    }
}

/// Whether a SCIM roles value names account_admin: `[{value: account_admin}]`
/// (a single object is accepted too). Any other role is refused.
pub fn names_account_admin(value: &serde_json::Value) -> Result<bool, DomainError> {
    let items = match value {
        serde_json::Value::Array(a) => a.iter().collect::<Vec<_>>(),
        serde_json::Value::Null => vec![],
        v => vec![v],
    };
    let mut named = false;
    for item in items {
        match item.get("value").and_then(serde_json::Value::as_str) {
            Some(ACCOUNT_ADMIN_ROLE) => named = true,
            Some(other) => {
                return Err(DomainError::Invalid(format!(
                    "{other} is not a role; only {ACCOUNT_ADMIN_ROLE} exists"
                )));
            }
            None => return Err(DomainError::Invalid("every role needs a value".into())),
        }
    }
    Ok(named)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn subjects_follow_the_kind() {
        let alice = AccountAdmin::user("alice");
        assert_eq!(alice.subject().unwrap(), user("alice"));
        let app = Uuid::new_v4();
        let sp = AccountAdmin::service_principal(app);
        assert_eq!(sp.subject().unwrap(), user(&app.to_string()));
        let g = Uuid::new_v4();
        assert_eq!(AccountAdmin::group(g).subject().unwrap(), group_members(g));
        let bad = AccountAdmin {
            kind: AdminKind::Group,
            principal: "eng".into(),
        };
        assert!(bad.subject().is_err());
        for k in [
            AdminKind::User,
            AdminKind::ServicePrincipal,
            AdminKind::Group,
        ] {
            assert_eq!(AdminKind::parse(k.as_str()).unwrap(), k);
        }
    }

    #[test]
    fn only_the_account_admin_role_is_named() {
        let one = json!([{ "value": "account_admin" }]);
        assert!(names_account_admin(&one).unwrap());
        assert!(names_account_admin(&json!({ "value": "account_admin" })).unwrap());
        assert!(!names_account_admin(&json!([])).unwrap());
        assert!(!names_account_admin(&json!(null)).unwrap());
        assert!(names_account_admin(&json!([{ "value": "owner" }])).is_err());
        assert!(names_account_admin(&json!([{}])).is_err());
    }
}
