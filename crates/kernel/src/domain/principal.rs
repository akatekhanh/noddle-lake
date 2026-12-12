//! Who is calling, and for which tenant (business-spec identity).

use uuid::Uuid;

/// The tenant a request is scoped to; resolved once from the token and never
/// changed within a request (P-TENANT-01).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tenant {
    pub account_id: Uuid,
    pub workspace_id: Uuid,
}

impl Tenant {
    /// The single development account and workspace of phase 1.
    pub fn dev() -> Self {
        Tenant {
            account_id: Uuid::new_v5(&Uuid::NAMESPACE_URL, b"noddle-lake:account:dev"),
            workspace_id: Uuid::new_v5(&Uuid::NAMESPACE_URL, b"noddle-lake:workspace:dev"),
        }
    }
}

/// An authenticated principal. The token identifies it only; it never carries
/// authorization (P-AUTHZ-03).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub name: String,
    pub tenant: Tenant,
    /// True for engines the platform does not run (identity.rules); platform
    /// job workers acting for a principal are internal.
    pub external: bool,
}

impl Principal {
    pub fn new(name: impl Into<String>, tenant: Tenant, external: bool) -> Self {
        Principal {
            name: name.into(),
            tenant,
            external,
        }
    }

    pub fn id(&self) -> Uuid {
        principal_id(&self.name)
    }

    /// A staff member reading an account under an approved support access
    /// grant (business-spec platform_operations.support_access). The name is
    /// `support:<staff>`; `:` is never valid in an account principal's name
    /// (PrincipalName), so no account identity can carry it.
    pub fn support(staff: &str, tenant: Tenant) -> Self {
        Principal::new(format!("{SUPPORT_PREFIX}{staff}"), tenant, true)
    }

    /// The staff member, when this is a support-access principal.
    pub fn support_staff(&self) -> Option<&str> {
        self.name.strip_prefix(SUPPORT_PREFIX)
    }
}

/// Prefix of a support-access principal's name (`Principal::support`).
pub const SUPPORT_PREFIX: &str = "support:";

/// The reserved principal of the platform's own jobs (business-spec identity).
pub const SYSTEM_PRINCIPAL: &str = "system";

/// A principal name no grant, member or owner may carry.
pub fn is_reserved_principal(name: &str) -> bool {
    name == SYSTEM_PRINCIPAL
}

/// UUIDv5(NAMESPACE_URL, "noddle-lake:user:<name>").
pub fn principal_id(name: &str) -> Uuid {
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("noddle-lake:user:{name}").as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_principals_name_their_staff_member() {
        let p = Principal::support("sam", Tenant::dev());
        assert_eq!(p.name, "support:sam");
        assert_eq!(p.support_staff(), Some("sam"));
        assert!(p.external);
        assert_eq!(
            Principal::new("sam", Tenant::dev(), true).support_staff(),
            None
        );
    }
}
