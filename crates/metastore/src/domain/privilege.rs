//! The privilege matrix (business-spec privileges) and workspace-object ACL
//! levels (business-spec workspace_objects). tests/contract_guards.rs checks
//! this table against the YAML.

use std::collections::BTreeMap;

use super::{DomainError, PrincipalName, SecurableKind};
use SecurableKind as K;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Privilege {
    UseCatalog,
    UseSchema,
    Select,
    Modify,
    Execute,
    ReadVolume,
    WriteVolume,
    CreateCatalog,
    CreateSchema,
    CreateTable,
    CreateVolume,
    CreateFunction,
    CreateModel,
    CreateStorageCredential,
    CreateExternalLocation,
    CreateConnection,
    UseConnection,
    CreateForeignCatalog,
    ReadFiles,
    WriteFiles,
    CreateExternalTable,
    ExternalUseSchema,
    ExternalUseLocation,
    Browse,
    Manage,
    AllPrivileges,
}

const LEAVES: &[SecurableKind] = &[
    K::Catalog,
    K::Schema,
    K::Table,
    K::View,
    K::Volume,
    K::Function,
    K::RegisteredModel,
    K::StorageCredential,
    K::ExternalLocation,
    K::Connection,
];

impl Privilege {
    pub const ALL: [Privilege; 26] = [
        Privilege::UseCatalog,
        Privilege::UseSchema,
        Privilege::Select,
        Privilege::Modify,
        Privilege::Execute,
        Privilege::ReadVolume,
        Privilege::WriteVolume,
        Privilege::CreateCatalog,
        Privilege::CreateSchema,
        Privilege::CreateTable,
        Privilege::CreateVolume,
        Privilege::CreateFunction,
        Privilege::CreateModel,
        Privilege::CreateStorageCredential,
        Privilege::CreateExternalLocation,
        Privilege::CreateConnection,
        Privilege::UseConnection,
        Privilege::CreateForeignCatalog,
        Privilege::ReadFiles,
        Privilege::WriteFiles,
        Privilege::CreateExternalTable,
        Privilege::ExternalUseSchema,
        Privilege::ExternalUseLocation,
        Privilege::Browse,
        Privilege::Manage,
        Privilege::AllPrivileges,
    ];

    /// Canonical spelling (business-spec, UC OSS): words separated by spaces.
    pub fn name(self) -> &'static str {
        match self {
            Privilege::UseCatalog => "USE CATALOG",
            Privilege::UseSchema => "USE SCHEMA",
            Privilege::Select => "SELECT",
            Privilege::Modify => "MODIFY",
            Privilege::Execute => "EXECUTE",
            Privilege::ReadVolume => "READ VOLUME",
            Privilege::WriteVolume => "WRITE VOLUME",
            Privilege::CreateCatalog => "CREATE CATALOG",
            Privilege::CreateSchema => "CREATE SCHEMA",
            Privilege::CreateTable => "CREATE TABLE",
            Privilege::CreateVolume => "CREATE VOLUME",
            Privilege::CreateFunction => "CREATE FUNCTION",
            Privilege::CreateModel => "CREATE MODEL",
            Privilege::CreateStorageCredential => "CREATE STORAGE CREDENTIAL",
            Privilege::CreateExternalLocation => "CREATE EXTERNAL LOCATION",
            Privilege::CreateConnection => "CREATE CONNECTION",
            Privilege::UseConnection => "USE CONNECTION",
            Privilege::CreateForeignCatalog => "CREATE FOREIGN CATALOG",
            Privilege::ReadFiles => "READ FILES",
            Privilege::WriteFiles => "WRITE FILES",
            Privilege::CreateExternalTable => "CREATE EXTERNAL TABLE",
            Privilege::ExternalUseSchema => "EXTERNAL USE SCHEMA",
            Privilege::ExternalUseLocation => "EXTERNAL USE LOCATION",
            Privilege::Browse => "BROWSE",
            Privilege::Manage => "MANAGE",
            Privilege::AllPrivileges => "ALL PRIVILEGES",
        }
    }

    /// Accepts the canonical spelling and the Databricks underscore alias
    /// (R-01), case-insensitively.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().replace('_', " ").to_ascii_uppercase();
        Privilege::ALL
            .into_iter()
            .find(|p| p.name() == norm)
            .ok_or_else(|| DomainError::UnknownPrivilege(raw.to_string()))
    }

    /// business-spec privileges[].applies_to
    pub fn applies_to(self) -> &'static [SecurableKind] {
        use Privilege as P;
        match self {
            P::UseCatalog | P::CreateSchema => &[K::Catalog],
            P::UseSchema
            | P::CreateTable
            | P::CreateVolume
            | P::CreateFunction
            | P::CreateModel => &[K::Catalog, K::Schema],
            P::ExternalUseSchema => &[K::Catalog, K::Schema],
            P::Select => &[K::Catalog, K::Schema, K::Table, K::View],
            P::Modify => &[K::Catalog, K::Schema, K::Table],
            P::Execute => &[K::Catalog, K::Schema, K::Function, K::RegisteredModel],
            P::ReadVolume | P::WriteVolume => &[K::Catalog, K::Schema, K::Volume],
            P::CreateCatalog | P::CreateStorageCredential | P::CreateConnection => &[K::Metastore],
            P::CreateExternalLocation => &[K::Metastore, K::StorageCredential],
            P::UseConnection | P::CreateForeignCatalog => &[K::Connection],
            P::ReadFiles | P::WriteFiles | P::CreateExternalTable => {
                &[K::StorageCredential, K::ExternalLocation]
            }
            P::ExternalUseLocation => &[K::ExternalLocation],
            P::Browse => &[K::Catalog, K::ExternalLocation],
            P::Manage | P::AllPrivileges => LEAVES,
        }
    }

    /// business-spec privileges[].requires
    pub fn requires(self) -> &'static [Privilege] {
        use Privilege as P;
        match self {
            P::UseSchema | P::CreateSchema => &[P::UseCatalog],
            P::Select
            | P::Execute
            | P::ReadVolume
            | P::CreateTable
            | P::CreateVolume
            | P::CreateFunction
            | P::CreateModel
            | P::ExternalUseSchema => &[P::UseCatalog, P::UseSchema],
            P::Modify => &[P::UseCatalog, P::UseSchema, P::Select],
            P::WriteVolume => &[P::UseCatalog, P::UseSchema, P::ReadVolume],
            _ => &[],
        }
    }

    /// business-spec privileges[ALL PRIVILEGES].excludes: what one ALL
    /// PRIVILEGES grant never expands to.
    pub fn excludes(self) -> &'static [Privilege] {
        match self {
            Privilege::AllPrivileges => &[
                Privilege::Manage,
                Privilege::ExternalUseSchema,
                Privilege::ExternalUseLocation,
            ],
            _ => &[],
        }
    }

    /// Never implied by ownership or ALL PRIVILEGES: only an explicit grant
    /// confers it (business-spec EXTERNAL USE SCHEMA / LOCATION notes).
    pub fn explicit_only(self) -> bool {
        matches!(
            self,
            Privilege::ExternalUseSchema | Privilege::ExternalUseLocation
        )
    }

    pub fn validate_on(self, kind: SecurableKind) -> Result<(), DomainError> {
        if self.applies_to().contains(&kind) {
            Ok(())
        } else {
            Err(DomainError::PrivilegeNotApplicable {
                privilege: self.name().to_string(),
                securable: kind.as_str().to_string(),
            })
        }
    }

    fn snake(self) -> String {
        self.name().to_ascii_lowercase().replace(' ', "_")
    }

    /// Direct-grant relation: g_select, g_use_catalog; ALL PRIVILEGES is one g_all (ADR-005).
    pub fn grant_relation(self) -> String {
        match self {
            Privilege::AllPrivileges => "g_all".to_string(),
            p => format!("g_{}", p.snake()),
        }
    }

    /// Effective relation the API checks (can_*); ALL PRIVILEGES is never checked itself.
    pub fn check_relation(self) -> Option<String> {
        match self {
            Privilege::AllPrivileges => None,
            p => Some(format!("can_{}", p.snake())),
        }
    }
}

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

/// One stored grant: principal holds privilege (name) on a securable.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Grant {
    pub principal: String,
    pub privilege: String,
}

/// UC PermissionsChange, parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionsChange<P> {
    pub principal: String,
    pub add: Vec<P>,
    pub remove: Vec<P>,
}

impl PermissionsChange<Privilege> {
    /// Parse and validate against applies_to (400 INVALID_PARAMETER_VALUE on failure).
    pub fn parse(
        principal: &str,
        add: &[String],
        remove: &[String],
        on: SecurableKind,
    ) -> Result<Self, DomainError> {
        let principal = PrincipalName::parse(principal)?.into_string();
        let parse = |v: &[String]| -> Result<Vec<Privilege>, DomainError> {
            v.iter()
                .map(|s| {
                    let p = Privilege::parse(s)?;
                    p.validate_on(on)?;
                    Ok(p)
                })
                .collect()
        };
        Ok(PermissionsChange {
            principal,
            add: parse(add)?,
            remove: parse(remove)?,
        })
    }
}

impl PermissionsChange<AclLevel> {
    pub fn parse_acl(
        principal: &str,
        add: &[String],
        remove: &[String],
    ) -> Result<Self, DomainError> {
        let principal = PrincipalName::parse(principal)?.into_string();
        let parse = |v: &[String]| -> Result<Vec<AclLevel>, DomainError> {
            v.iter()
                .map(|s| {
                    let l = AclLevel::parse(s)?;
                    l.grant_relation()?;
                    Ok(l)
                })
                .collect()
        };
        Ok(PermissionsChange {
            principal,
            add: parse(add)?,
            remove: parse(remove)?,
        })
    }
}

/// UC PrivilegeAssignment: a principal and every privilege it holds directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivilegeAssignment {
    pub principal: String,
    pub privileges: Vec<String>,
}

/// Group grants by principal, principals and privileges sorted.
pub fn assignments(grants: impl IntoIterator<Item = Grant>) -> Vec<PrivilegeAssignment> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for g in grants {
        by.entry(g.principal).or_default().push(g.privilege);
    }
    by.into_iter()
        .map(|(principal, mut privileges)| {
            privileges.sort();
            privileges.dedup();
            PrivilegeAssignment {
                principal,
                privileges,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_spellings() {
        assert_eq!(
            Privilege::parse("USE CATALOG").unwrap(),
            Privilege::UseCatalog
        );
        assert_eq!(
            Privilege::parse("use_catalog").unwrap(),
            Privilege::UseCatalog
        );
        assert_eq!(
            Privilege::parse("ALL_PRIVILEGES").unwrap(),
            Privilege::AllPrivileges
        );
        assert!(Privilege::parse("FLY").is_err());
    }

    #[test]
    fn relations_follow_the_model_naming() {
        assert_eq!(Privilege::Select.grant_relation(), "g_select");
        assert_eq!(Privilege::AllPrivileges.grant_relation(), "g_all");
        assert_eq!(
            Privilege::ExternalUseSchema.check_relation().unwrap(),
            "can_external_use_schema"
        );
        assert_eq!(
            AclLevel::CanManageRun.grant_relation().unwrap(),
            "g_can_manage_run"
        );
        assert_eq!(AclLevel::CanView.check_relation(), "can_view");
        assert_eq!(AclLevel::IsOwner.check_relation(), "owner");
    }

    #[test]
    fn applies_to_is_enforced() {
        assert!(
            PermissionsChange::parse("bob", &["SELECT".into()], &[], SecurableKind::Table).is_ok()
        );
        let err =
            PermissionsChange::parse("bob", &["USE CATALOG".into()], &[], SecurableKind::Table)
                .unwrap_err();
        assert!(matches!(err, DomainError::PrivilegeNotApplicable { .. }));
        assert!(PermissionsChange::parse_acl("bob", &["IS_OWNER".into()], &[]).is_err());
    }

    #[test]
    fn principals_that_cannot_be_tuple_ids_are_refused() {
        for bad in ["a b", "*", "user:x", "g#member", ""] {
            let grant =
                PermissionsChange::parse(bad, &["SELECT".into()], &[], SecurableKind::Table);
            assert!(
                matches!(grant, Err(DomainError::InvalidName(..))),
                "{bad:?}"
            );
            assert!(PermissionsChange::parse_acl(bad, &["CAN_VIEW".into()], &[]).is_err());
        }
        assert!(
            PermissionsChange::parse_acl("alice@example.com", &["CAN_VIEW".into()], &[]).is_ok()
        );
    }
}
