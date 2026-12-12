//! The job ACL ladder (business-spec workspace_objects, type job).

use lake_kernel::domain::{DomainError, PermissionsChange};

/// Workspace-object ACL ladder (business-spec workspace_objects, type job).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AclLevel {
    CanView,
    CanManageRun,
    CanManage,
    IsOwner,
}

impl AclLevel {
    pub const ALL: [AclLevel; 4] = [
        AclLevel::CanView,
        AclLevel::CanManageRun,
        AclLevel::CanManage,
        AclLevel::IsOwner,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AclLevel::CanView => "CAN_VIEW",
            AclLevel::CanManageRun => "CAN_MANAGE_RUN",
            AclLevel::CanManage => "CAN_MANAGE",
            AclLevel::IsOwner => "IS_OWNER",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().replace(' ', "_").to_ascii_uppercase();
        AclLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::UnknownAclLevel(raw.to_string()))
    }

    /// Relation a grant of this level writes; IS_OWNER is ownership, not a grant.
    pub fn grant_relation(self) -> Result<String, DomainError> {
        match self {
            AclLevel::IsOwner => Err(DomainError::Invalid(
                "IS_OWNER is set by ownership transfer, not granted".into(),
            )),
            l => Ok(format!("g_{}", l.name().to_ascii_lowercase())),
        }
    }

    pub fn check_relation(self) -> String {
        match self {
            AclLevel::IsOwner => "owner".to_string(),
            l => l.name().to_ascii_lowercase(),
        }
    }
}

/// Parse one ACL change of a job; IS_OWNER is refused (400 INVALID_PARAMETER_VALUE).
pub fn acl_change(
    principal: &str,
    add: &[String],
    remove: &[String],
) -> Result<PermissionsChange<AclLevel>, DomainError> {
    PermissionsChange::parse_with(principal, add, remove, |s| {
        let l = AclLevel::parse(s)?;
        l.grant_relation()?;
        Ok(l)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relations_follow_the_model_naming() {
        assert_eq!(
            AclLevel::CanManageRun.grant_relation().unwrap(),
            "g_can_manage_run"
        );
        assert_eq!(AclLevel::CanView.check_relation(), "can_view");
        assert_eq!(AclLevel::IsOwner.check_relation(), "owner");
    }

    #[test]
    fn is_owner_is_never_granted() {
        assert!(acl_change("bob", &["IS_OWNER".into()], &[]).is_err());
    }

    #[test]
    fn principals_that_cannot_be_tuple_ids_are_refused() {
        for bad in ["a b", "*", "user:x", "g#member", ""] {
            assert!(acl_change(bad, &["CAN_VIEW".into()], &[]).is_err());
        }
        assert!(acl_change("alice@example.com", &["CAN_VIEW".into()], &[]).is_ok());
    }
}
