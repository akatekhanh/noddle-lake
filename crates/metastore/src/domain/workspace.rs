//! Workspaces, admin scopes and catalog bindings (business-spec admin_scopes,
//! workspace_binding).

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::DomainError;

/// A workspace of the account. Principals act only in workspaces they are a
/// MEMBER of; the calling workspace travels in the token.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
}

impl Workspace {
    /// Name of the account's default workspace, where tokens without a
    /// workspace act (every principal is a member of it).
    pub const DEFAULT_NAME: &'static str = "default";
}

/// Levels of the admin_scopes ladders (account and workspace).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AdminLevel {
    AccountAdmin,
    Member,
    WorkspaceAdmin,
}

impl AdminLevel {
    pub const ALL: [AdminLevel; 3] = [
        AdminLevel::AccountAdmin,
        AdminLevel::Member,
        AdminLevel::WorkspaceAdmin,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AdminLevel::AccountAdmin => "ACCOUNT_ADMIN",
            AdminLevel::Member => "MEMBER",
            AdminLevel::WorkspaceAdmin => "WORKSPACE_ADMIN",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().replace(' ', "_").to_ascii_uppercase();
        AdminLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::UnknownAclLevel(raw.to_string()))
    }

    /// The scope type the level belongs to (`account` or `workspace`).
    pub fn scope(self) -> &'static str {
        match self {
            AdminLevel::AccountAdmin => "account",
            AdminLevel::Member | AdminLevel::WorkspaceAdmin => "workspace",
        }
    }

    /// Effective relation the API checks.
    pub fn check_relation(self) -> String {
        format!("can_{}", self.name().to_ascii_lowercase())
    }

    /// Stored relation a membership row writes (`member`, `admin`).
    pub fn grant_relation(self) -> &'static str {
        match self {
            AdminLevel::Member => "member",
            AdminLevel::AccountAdmin | AdminLevel::WorkspaceAdmin => "admin",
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

/// business-spec workspace_binding.isolation_modes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsolationMode {
    Open,
    Isolated,
}

impl IsolationMode {
    /// UC spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            IsolationMode::Open => "OPEN",
            IsolationMode::Isolated => "ISOLATED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "OPEN" => Ok(IsolationMode::Open),
            "ISOLATED" => Ok(IsolationMode::Isolated),
            _ => Err(DomainError::Invalid(format!(
                "unknown isolation_mode {raw:?} (OPEN or ISOLATED)"
            ))),
        }
    }
}

/// business-spec workspace_binding.binding_types
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingType {
    ReadWrite,
    ReadOnly,
}

impl BindingType {
    /// Wire spelling (Databricks bindings API).
    pub fn as_str(self) -> &'static str {
        match self {
            BindingType::ReadWrite => "BINDING_TYPE_READ_WRITE",
            BindingType::ReadOnly => "BINDING_TYPE_READ_ONLY",
        }
    }

    /// Accepts `read_write`, `READ_WRITE` and `BINDING_TYPE_READ_WRITE` (same for read_only).
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().to_ascii_uppercase();
        match norm.strip_prefix("BINDING_TYPE_").unwrap_or(&norm) {
            "READ_WRITE" => Ok(BindingType::ReadWrite),
            "READ_ONLY" => Ok(BindingType::ReadOnly),
            _ => Err(DomainError::Invalid(format!(
                "unknown binding_type {raw:?} (read_write or read_only)"
            ))),
        }
    }

    /// The catalog relation a binding writes.
    pub fn relation(self) -> &'static str {
        match self {
            BindingType::ReadWrite => "bound_rw",
            BindingType::ReadOnly => "bound_ro",
        }
    }
}

/// One workspace a catalog is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogBinding {
    pub workspace_id: Uuid,
    pub binding_type: BindingType,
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
        assert_eq!(
            AdminLevel::parse_workspace_role("member").unwrap(),
            AdminLevel::Member
        );
    }

    #[test]
    fn binding_types_accept_every_spelling() {
        for raw in ["read_only", "READ_ONLY", "BINDING_TYPE_READ_ONLY"] {
            assert_eq!(BindingType::parse(raw).unwrap(), BindingType::ReadOnly);
        }
        assert!(BindingType::parse("write").is_err());
        assert_eq!(
            IsolationMode::parse("isolated").unwrap(),
            IsolationMode::Isolated
        );
    }
}
