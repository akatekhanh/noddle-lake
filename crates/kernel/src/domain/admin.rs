//! Levels of the admin_scopes ladders (business-spec admin_scopes): the
//! platform, account and workspace roles, and the roles on groups and service
//! principals (identity_objects.roles), that are not grants on a securable.

use super::DomainError;

/// Levels of the admin_scopes ladders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AdminLevel {
    /// The platform plane's operator (ADR-024). Answered from configuration
    /// (LAKE_PLATFORM_ADMINS), never stored as a tuple: a platform admin is
    /// not a principal of any account.
    PlatformAdmin,
    AccountAdmin,
    Member,
    WorkspaceAdmin,
    GroupAssumer,
    GroupManager,
    ServicePrincipalUser,
    ServicePrincipalManager,
}

impl AdminLevel {
    pub const ALL: [AdminLevel; 8] = [
        AdminLevel::PlatformAdmin,
        AdminLevel::AccountAdmin,
        AdminLevel::Member,
        AdminLevel::WorkspaceAdmin,
        AdminLevel::GroupAssumer,
        AdminLevel::GroupManager,
        AdminLevel::ServicePrincipalUser,
        AdminLevel::ServicePrincipalManager,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AdminLevel::PlatformAdmin => "PLATFORM_ADMIN",
            AdminLevel::AccountAdmin => "ACCOUNT_ADMIN",
            AdminLevel::Member => "MEMBER",
            AdminLevel::WorkspaceAdmin => "WORKSPACE_ADMIN",
            AdminLevel::GroupAssumer => "GROUP_ASSUMER",
            AdminLevel::GroupManager => "GROUP_MANAGER",
            AdminLevel::ServicePrincipalUser => "SERVICE_PRINCIPAL_USER",
            AdminLevel::ServicePrincipalManager => "SERVICE_PRINCIPAL_MANAGER",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().replace(' ', "_").to_ascii_uppercase();
        AdminLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::UnknownAclLevel(raw.to_string()))
    }

    /// The scope type the level belongs to (`platform`, `account`,
    /// `workspace`, `group` or `service_principal`).
    pub fn scope(self) -> &'static str {
        match self {
            AdminLevel::PlatformAdmin => "platform",
            AdminLevel::AccountAdmin => "account",
            AdminLevel::Member | AdminLevel::WorkspaceAdmin => "workspace",
            AdminLevel::GroupAssumer | AdminLevel::GroupManager => "group",
            AdminLevel::ServicePrincipalUser | AdminLevel::ServicePrincipalManager => {
                "service_principal"
            }
        }
    }

    /// Effective relation the API checks.
    pub fn check_relation(self) -> String {
        format!("can_{}", self.name().to_ascii_lowercase())
    }

    /// Stored relation a membership or role row writes (`member`,
    /// `admin`; `manager`, `assumer`, `user` for identity roles). The
    /// platform admin is never written (see PlatformAdmin).
    pub fn grant_relation(self) -> &'static str {
        match self {
            AdminLevel::PlatformAdmin => "platform_admin",
            AdminLevel::Member => "member",
            AdminLevel::AccountAdmin | AdminLevel::WorkspaceAdmin => "admin",
            AdminLevel::GroupManager | AdminLevel::ServicePrincipalManager => "manager",
            AdminLevel::GroupAssumer => "assumer",
            AdminLevel::ServicePrincipalUser => "sp_user",
        }
    }

    /// Workspace roles a member list may carry.
    pub fn parse_workspace_role(raw: &str) -> Result<Self, DomainError> {
        let level = Self::parse(raw)?;
        if level.scope() != "workspace" {
            return Err(DomainError::Invalid(format!(
                "{} is not a workspace role",
                level.name()
            )));
        }
        Ok(level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_map_to_model_relations() {
        assert_eq!(AdminLevel::Member.check_relation(), "can_member");
        assert_eq!(
            AdminLevel::WorkspaceAdmin.check_relation(),
            "can_workspace_admin"
        );
        assert_eq!(
            AdminLevel::AccountAdmin.check_relation(),
            "can_account_admin"
        );
        assert!(AdminLevel::parse_workspace_role("ACCOUNT_ADMIN").is_err());
        assert!(AdminLevel::parse_workspace_role("PLATFORM_ADMIN").is_err());
        assert_eq!(
            AdminLevel::PlatformAdmin.check_relation(),
            "can_platform_admin"
        );
        assert!(AdminLevel::parse_workspace_role("GROUP_MANAGER").is_err());
        assert_eq!(
            AdminLevel::ServicePrincipalUser.check_relation(),
            "can_service_principal_user"
        );
        assert_eq!(AdminLevel::ServicePrincipalUser.grant_relation(), "sp_user");
        assert_eq!(
            AdminLevel::parse_workspace_role("member").unwrap(),
            AdminLevel::Member
        );
    }
}
