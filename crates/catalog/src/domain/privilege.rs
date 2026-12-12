//! The privilege matrix (business-spec privileges). tests/contract_guards.rs
//! checks this table against the YAML.

use lake_kernel::domain::{DomainError, PermissionsChange};

use super::SecurableKind;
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
    ReadMetadata,
    ApplyTag,
    CreateMaterializedView,
    Refresh,
    CreateModelVersion,
    CreateServiceCredential,
    Access,
    CreateExternalVolume,
    CreateManagedStorage,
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
    K::ServiceCredential,
];

/// Every type READ METADATA applies to (business-spec privileges).
const WITH_METADATA: &[SecurableKind] = &[
    K::Metastore,
    K::Catalog,
    K::Schema,
    K::Table,
    K::View,
    K::Volume,
    K::Function,
    K::RegisteredModel,
    K::StorageCredential,
    K::ServiceCredential,
    K::ExternalLocation,
    K::Connection,
];

impl Privilege {
    pub const ALL: [Privilege; 35] = [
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
        Privilege::ReadMetadata,
        Privilege::ApplyTag,
        Privilege::CreateMaterializedView,
        Privilege::Refresh,
        Privilege::CreateModelVersion,
        Privilege::CreateServiceCredential,
        Privilege::Access,
        Privilege::CreateExternalVolume,
        Privilege::CreateManagedStorage,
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
            Privilege::ReadMetadata => "READ METADATA",
            Privilege::ApplyTag => "APPLY TAG",
            Privilege::CreateMaterializedView => "CREATE MATERIALIZED VIEW",
            Privilege::Refresh => "REFRESH",
            Privilege::CreateModelVersion => "CREATE MODEL VERSION",
            Privilege::CreateServiceCredential => "CREATE SERVICE CREDENTIAL",
            Privilege::Access => "ACCESS",
            Privilege::CreateExternalVolume => "CREATE EXTERNAL VOLUME",
            Privilege::CreateManagedStorage => "CREATE MANAGED STORAGE",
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
            P::ReadMetadata => WITH_METADATA,
            P::ApplyTag => &[
                K::Catalog,
                K::Schema,
                K::Table,
                K::View,
                K::Volume,
                K::RegisteredModel,
            ],
            P::CreateMaterializedView => &[K::Catalog, K::Schema],
            P::Refresh => &[K::Catalog, K::Schema],
            P::CreateModelVersion => &[K::RegisteredModel],
            P::CreateServiceCredential => &[K::Metastore],
            P::Access => &[K::ServiceCredential],
            P::CreateExternalVolume | P::CreateManagedStorage => &[K::ExternalLocation],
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
            | P::ExternalUseSchema
            | P::ApplyTag
            | P::CreateMaterializedView
            | P::Refresh
            | P::CreateModelVersion => &[P::UseCatalog, P::UseSchema],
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
                Privilege::ReadMetadata,
                Privilege::ExternalUseSchema,
                Privilege::ExternalUseLocation,
            ],
            _ => &[],
        }
    }

    /// Never implied by one ALL PRIVILEGES grant (AC-UC-02): the excludes
    /// (READ METADATA among them, a child of MANAGE that ownership and
    /// MANAGE confer instead).
    pub fn outside_all_privileges(self) -> bool {
        Privilege::AllPrivileges.excludes().contains(&self)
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

/// Parse one UC PermissionsChange of privileges and validate each against
/// applies_to (400 INVALID_PARAMETER_VALUE on failure).
pub fn privilege_change(
    principal: &str,
    add: &[String],
    remove: &[String],
    on: SecurableKind,
) -> Result<PermissionsChange<Privilege>, DomainError> {
    PermissionsChange::parse_with(principal, add, remove, |s| {
        let p = Privilege::parse(s)?;
        p.validate_on(on)?;
        Ok(p)
    })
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
    }

    // covers("AC-UC-02")
    #[test]
    fn all_privileges_never_reaches_manage_read_metadata_or_external_use() {
        for p in [
            Privilege::Manage,
            Privilege::ReadMetadata,
            Privilege::ExternalUseSchema,
            Privilege::ExternalUseLocation,
        ] {
            assert!(p.outside_all_privileges(), "{}", p.name());
        }
        assert!(!Privilege::ReadVolume.outside_all_privileges());
        assert_eq!(
            Privilege::parse("read_metadata").unwrap(),
            Privilege::ReadMetadata
        );
        assert!(
            Privilege::ReadMetadata
                .applies_to()
                .contains(&SecurableKind::Metastore)
        );
    }

    #[test]
    fn applies_to_is_enforced() {
        assert!(privilege_change("bob", &["SELECT".into()], &[], SecurableKind::Table).is_ok());
        let err = privilege_change("bob", &["USE CATALOG".into()], &[], SecurableKind::Table)
            .unwrap_err();
        assert!(matches!(err, DomainError::PrivilegeNotApplicable { .. }));
    }

    #[test]
    fn principals_that_cannot_be_tuple_ids_are_refused() {
        for bad in ["a b", "*", "user:x", "g#member", ""] {
            let grant = privilege_change(bad, &["SELECT".into()], &[], SecurableKind::Table);
            assert!(
                matches!(grant, Err(DomainError::InvalidName(..))),
                "{bad:?}"
            );
        }
    }
}
