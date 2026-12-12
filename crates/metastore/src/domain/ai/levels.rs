//! ACL ladders of the AI workspace objects (business-spec workspace_objects
//! serving_endpoint and vector_search_endpoint, authz/model.fga). A level
//! includes every level before it; the creator is the owner and manages.

use lake_kernel::domain::{DomainError, PermissionsChange};

/// serving_endpoint: CAN_VIEW < CAN_QUERY < CAN_MANAGE.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ServingLevel {
    CanView,
    CanQuery,
    CanManage,
}

/// vector_search_endpoint: CAN_USE < CAN_MANAGE.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VectorLevel {
    CanUse,
    CanManage,
}

fn normalise(raw: &str) -> String {
    raw.trim().replace(' ', "_").to_ascii_uppercase()
}

impl ServingLevel {
    pub const ALL: [ServingLevel; 3] = [
        ServingLevel::CanView,
        ServingLevel::CanQuery,
        ServingLevel::CanManage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ServingLevel::CanView => "CAN_VIEW",
            ServingLevel::CanQuery => "CAN_QUERY",
            ServingLevel::CanManage => "CAN_MANAGE",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = normalise(raw);
        ServingLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::UnknownAclLevel(raw.to_string()))
    }

    /// The g_* relation a grant of this level writes.
    pub fn grant_relation(self) -> String {
        format!("g_{}", self.name().to_ascii_lowercase())
    }

    /// The can_* relation of authz/model.fga.
    pub fn check_relation(self) -> String {
        self.name().to_ascii_lowercase()
    }

    /// The highest level held, from answers to can_manage, can_query and can_view.
    pub fn highest(manage: bool, query: bool, view: bool) -> Option<Self> {
        if manage {
            Some(ServingLevel::CanManage)
        } else if query {
            Some(ServingLevel::CanQuery)
        } else {
            view.then_some(ServingLevel::CanView)
        }
    }
}

impl VectorLevel {
    pub const ALL: [VectorLevel; 2] = [VectorLevel::CanUse, VectorLevel::CanManage];

    pub fn name(self) -> &'static str {
        match self {
            VectorLevel::CanUse => "CAN_USE",
            VectorLevel::CanManage => "CAN_MANAGE",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = normalise(raw);
        VectorLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::UnknownAclLevel(raw.to_string()))
    }

    pub fn grant_relation(self) -> String {
        format!("g_{}", self.name().to_ascii_lowercase())
    }

    pub fn check_relation(self) -> String {
        self.name().to_ascii_lowercase()
    }

    /// The highest level held, from answers to can_manage and can_use.
    pub fn highest(manage: bool, can_use: bool) -> Option<Self> {
        if manage {
            Some(VectorLevel::CanManage)
        } else {
            can_use.then_some(VectorLevel::CanUse)
        }
    }
}

/// Parse one ACL change of a serving endpoint (for the permissions API).
pub fn serving_change(
    principal: &str,
    add: &[String],
    remove: &[String],
) -> Result<PermissionsChange<ServingLevel>, DomainError> {
    PermissionsChange::parse_with(principal, add, remove, ServingLevel::parse)
}

/// Parse one ACL change of a vector search endpoint (for the permissions API).
pub fn vector_change(
    principal: &str,
    add: &[String],
    remove: &[String],
) -> Result<PermissionsChange<VectorLevel>, DomainError> {
    PermissionsChange::parse_with(principal, add, remove, VectorLevel::parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_round_trip_and_map_to_the_model() {
        for l in ServingLevel::ALL {
            assert_eq!(ServingLevel::parse(l.name()).unwrap(), l);
        }
        assert_eq!(
            ServingLevel::parse("can query").unwrap(),
            ServingLevel::CanQuery
        );
        assert_eq!(ServingLevel::CanQuery.grant_relation(), "g_can_query");
        assert_eq!(ServingLevel::CanView.check_relation(), "can_view");
        assert_eq!(
            VectorLevel::parse("CAN_USE").unwrap().check_relation(),
            "can_use"
        );
        assert!(ServingLevel::parse("IS_OWNER").is_err());
        assert!(VectorLevel::parse("CAN_QUERY").is_err());
    }

    #[test]
    fn the_highest_level_wins() {
        assert_eq!(
            ServingLevel::highest(false, true, true),
            Some(ServingLevel::CanQuery)
        );
        assert_eq!(ServingLevel::highest(false, false, false), None);
        assert_eq!(
            VectorLevel::highest(true, true),
            Some(VectorLevel::CanManage)
        );
        assert_eq!(VectorLevel::highest(false, false), None);
    }
}
