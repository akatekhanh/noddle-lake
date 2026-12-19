//! The dashboard ACL ladder (business-spec workspace_objects dashboard,
//! authz/model.fga): CAN_VIEW < CAN_RUN < CAN_EDIT < CAN_MANAGE < IS_OWNER.

use lake_kernel::domain::{DomainError, PermissionsChange};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DashboardLevel {
    CanView,
    CanRun,
    CanEdit,
    CanManage,
    IsOwner,
}

impl DashboardLevel {
    pub const ALL: [DashboardLevel; 5] = [
        DashboardLevel::CanView,
        DashboardLevel::CanRun,
        DashboardLevel::CanEdit,
        DashboardLevel::CanManage,
        DashboardLevel::IsOwner,
    ];

    /// The levels a grant may name (IS_OWNER is ownership).
    pub const GRANTABLE: [DashboardLevel; 4] = [
        DashboardLevel::CanView,
        DashboardLevel::CanRun,
        DashboardLevel::CanEdit,
        DashboardLevel::CanManage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DashboardLevel::CanView => "CAN_VIEW",
            DashboardLevel::CanRun => "CAN_RUN",
            DashboardLevel::CanEdit => "CAN_EDIT",
            DashboardLevel::CanManage => "CAN_MANAGE",
            DashboardLevel::IsOwner => "IS_OWNER",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().replace(' ', "_").to_ascii_uppercase();
        DashboardLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::UnknownAclLevel(raw.to_string()))
    }

    /// The g_* relation a grant writes; IS_OWNER is never granted.
    pub fn grant_relation(self) -> Result<String, DomainError> {
        match self {
            DashboardLevel::IsOwner => Err(DomainError::Invalid(
                "IS_OWNER is set by ownership transfer, not granted".into(),
            )),
            l => Ok(format!("g_{}", l.name().to_ascii_lowercase())),
        }
    }

    /// The can_* relation of authz/model.fga.
    pub fn check_relation(self) -> String {
        match self {
            DashboardLevel::IsOwner => "owner".to_string(),
            l => l.name().to_ascii_lowercase(),
        }
    }

    /// CAN_RUN and above see (and run) the draft.
    pub fn sees_draft(self) -> bool {
        self >= DashboardLevel::CanRun
    }

    /// CAN_EDIT and above change and publish the draft.
    pub fn edits(self) -> bool {
        self >= DashboardLevel::CanEdit
    }
}

/// Parse one ACL change of a dashboard; IS_OWNER is refused.
pub fn dashboard_change(
    principal: &str,
    add: &[String],
    remove: &[String],
) -> Result<PermissionsChange<DashboardLevel>, DomainError> {
    PermissionsChange::parse_with(principal, add, remove, |s| {
        let l = DashboardLevel::parse(s)?;
        l.grant_relation()?;
        Ok(l)
    })
}
