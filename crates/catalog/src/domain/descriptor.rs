//! The securable registry (architecture.yaml code_structure.catalog_access
//! securable_kinds): one descriptor per business-spec securable type. A new
//! type is a descriptor here plus its access paths in `access`, never checks
//! scattered over handlers. tests/contract_guards.rs keeps the descriptors
//! equal to business-spec securables and privileges and to the types of
//! authz/model.fga.

use lake_kernel::domain::AuthzKind;

use super::{Privilege, SecurableKind};
use Privilege as P;
use SecurableKind as K;

/// Where an access requirement is checked, relative to the securable asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Itself,
    Parent,
}

/// Everything the catalog needs to know about one securable type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecurableDescriptor {
    pub kind: SecurableKind,
    /// business-spec securables[].parent; None when the parent is the account.
    pub parent: Option<SecurableKind>,
    /// Every privilege whose business-spec applies_to names this type.
    pub privileges: &'static [Privilege],
    /// The OpenFGA type of its tuples; None while the type is not served.
    pub authz_type: Option<AuthzKind>,
    /// Levels of its full name: 1 for `catalog`, 3 for `catalog.schema.table`.
    pub name_levels: usize,
    /// Its data lives at a storage location credentials can be vended for.
    pub has_storage: bool,
    /// Takes row filters and column masks (business-spec policies).
    pub takes_policies: bool,
    /// Can be bound to workspaces (business-spec workspace_binding).
    pub bindable: bool,
    /// Shows its metadata (browse_metadata): BROWSE on a catalog, READ
    /// METADATA on every other type (authz/model.fga implies it from BROWSE
    /// on the catalog and from the type's usage or read privilege).
    pub browse: Option<Privilege>,
    /// Opens it as a container for what it holds.
    pub usage: Option<Privilege>,
    /// Reads its data.
    pub read: Option<Privilege>,
    /// Writes its data.
    pub write: Option<Privilege>,
    /// What its parent needs to create one.
    pub create: Option<Privilege>,
    /// What an external engine also needs before credentials for its data.
    pub external_use: Option<(Privilege, On)>,
}

const NONE: SecurableDescriptor = SecurableDescriptor {
    kind: K::Metastore,
    parent: None,
    privileges: &[],
    authz_type: None,
    name_levels: 1,
    has_storage: false,
    takes_policies: false,
    bindable: false,
    browse: None,
    usage: None,
    read: None,
    write: None,
    create: None,
    external_use: None,
};

const METASTORE: SecurableDescriptor = SecurableDescriptor {
    kind: K::Metastore,
    privileges: &[
        P::CreateCatalog,
        P::CreateStorageCredential,
        P::CreateExternalLocation,
        P::CreateConnection,
        P::ReadMetadata,
        P::CreateServiceCredential,
    ],
    authz_type: Some(AuthzKind::Metastore),
    ..NONE
};

const CATALOG: SecurableDescriptor = SecurableDescriptor {
    kind: K::Catalog,
    parent: Some(K::Metastore),
    privileges: &[
        P::UseCatalog,
        P::UseSchema,
        P::Select,
        P::Modify,
        P::Execute,
        P::ReadVolume,
        P::WriteVolume,
        P::CreateSchema,
        P::CreateTable,
        P::CreateVolume,
        P::CreateFunction,
        P::CreateModel,
        P::ExternalUseSchema,
        P::Browse,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
        P::ApplyTag,
        P::CreateMaterializedView,
        P::Refresh,
    ],
    authz_type: Some(AuthzKind::Catalog),
    bindable: true,
    browse: Some(P::Browse),
    usage: Some(P::UseCatalog),
    create: Some(P::CreateCatalog),
    ..NONE
};

const SCHEMA: SecurableDescriptor = SecurableDescriptor {
    kind: K::Schema,
    parent: Some(K::Catalog),
    privileges: &[
        P::UseSchema,
        P::Select,
        P::Modify,
        P::Execute,
        P::ReadVolume,
        P::WriteVolume,
        P::CreateTable,
        P::CreateVolume,
        P::CreateFunction,
        P::CreateModel,
        P::ExternalUseSchema,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
        P::ApplyTag,
        P::CreateMaterializedView,
        P::Refresh,
    ],
    authz_type: Some(AuthzKind::Schema),
    name_levels: 2,
    browse: Some(P::ReadMetadata),
    usage: Some(P::UseSchema),
    create: Some(P::CreateSchema),
    ..NONE
};

const TABLE: SecurableDescriptor = SecurableDescriptor {
    kind: K::Table,
    parent: Some(K::Schema),
    privileges: &[
        P::Select,
        P::Modify,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
        P::ApplyTag,
    ],
    authz_type: Some(AuthzKind::Table),
    name_levels: 3,
    has_storage: true,
    takes_policies: true,
    browse: Some(P::ReadMetadata),
    read: Some(P::Select),
    write: Some(P::Modify),
    create: Some(P::CreateTable),
    external_use: Some((P::ExternalUseSchema, On::Parent)),
    ..NONE
};

const VIEW: SecurableDescriptor = SecurableDescriptor {
    kind: K::View,
    parent: Some(K::Schema),
    privileges: &[
        P::Select,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
        P::ApplyTag,
    ],
    name_levels: 3,
    browse: Some(P::ReadMetadata),
    read: Some(P::Select),
    create: Some(P::CreateTable),
    ..NONE
};

const VOLUME: SecurableDescriptor = SecurableDescriptor {
    kind: K::Volume,
    parent: Some(K::Schema),
    privileges: &[
        P::ReadVolume,
        P::WriteVolume,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
        P::ApplyTag,
    ],
    authz_type: Some(AuthzKind::Volume),
    name_levels: 3,
    has_storage: true,
    browse: Some(P::ReadMetadata),
    read: Some(P::ReadVolume),
    write: Some(P::WriteVolume),
    create: Some(P::CreateVolume),
    external_use: Some((P::ExternalUseSchema, On::Parent)),
    ..NONE
};

const FUNCTION: SecurableDescriptor = SecurableDescriptor {
    kind: K::Function,
    parent: Some(K::Schema),
    privileges: &[P::Execute, P::Manage, P::AllPrivileges, P::ReadMetadata],
    authz_type: Some(AuthzKind::Function),
    name_levels: 3,
    browse: Some(P::ReadMetadata),
    read: Some(P::Execute),
    create: Some(P::CreateFunction),
    ..NONE
};

const REGISTERED_MODEL: SecurableDescriptor = SecurableDescriptor {
    kind: K::RegisteredModel,
    parent: Some(K::Schema),
    privileges: &[
        P::Execute,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
        P::ApplyTag,
        P::CreateModelVersion,
    ],
    authz_type: Some(AuthzKind::RegisteredModel),
    name_levels: 3,
    has_storage: true,
    browse: Some(P::ReadMetadata),
    read: Some(P::Execute),
    write: Some(P::CreateModelVersion),
    create: Some(P::CreateModel),
    ..NONE
};

const STORAGE_CREDENTIAL: SecurableDescriptor = SecurableDescriptor {
    kind: K::StorageCredential,
    parent: Some(K::Metastore),
    privileges: &[
        P::CreateExternalLocation,
        P::ReadFiles,
        P::WriteFiles,
        P::CreateExternalTable,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
    ],
    authz_type: Some(AuthzKind::StorageCredential),
    browse: Some(P::ReadMetadata),
    read: Some(P::ReadFiles),
    write: Some(P::WriteFiles),
    create: Some(P::CreateStorageCredential),
    ..NONE
};

const EXTERNAL_LOCATION: SecurableDescriptor = SecurableDescriptor {
    kind: K::ExternalLocation,
    parent: Some(K::Metastore),
    privileges: &[
        P::ReadFiles,
        P::WriteFiles,
        P::CreateExternalTable,
        P::ExternalUseLocation,
        P::Browse,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
        P::CreateExternalVolume,
        P::CreateManagedStorage,
    ],
    authz_type: Some(AuthzKind::ExternalLocation),
    has_storage: true,
    browse: Some(P::ReadMetadata),
    read: Some(P::ReadFiles),
    write: Some(P::WriteFiles),
    create: Some(P::CreateExternalLocation),
    external_use: Some((P::ExternalUseLocation, On::Itself)),
    ..NONE
};

const CONNECTION: SecurableDescriptor = SecurableDescriptor {
    kind: K::Connection,
    parent: Some(K::Metastore),
    privileges: &[
        P::UseConnection,
        P::CreateForeignCatalog,
        P::Manage,
        P::AllPrivileges,
        P::ReadMetadata,
    ],
    authz_type: Some(AuthzKind::Connection),
    browse: Some(P::ReadMetadata),
    usage: Some(P::UseConnection),
    create: Some(P::CreateConnection),
    ..NONE
};

const SERVICE_CREDENTIAL: SecurableDescriptor = SecurableDescriptor {
    kind: K::ServiceCredential,
    parent: Some(K::Metastore),
    privileges: &[P::Manage, P::AllPrivileges, P::ReadMetadata, P::Access],
    authz_type: Some(AuthzKind::ServiceCredential),
    browse: Some(P::ReadMetadata),
    usage: Some(P::Access),
    create: Some(P::CreateServiceCredential),
    ..NONE
};

/// Every descriptor, in business-spec order.
pub const DESCRIPTORS: [SecurableDescriptor; 12] = [
    METASTORE,
    CATALOG,
    SCHEMA,
    TABLE,
    VIEW,
    VOLUME,
    FUNCTION,
    REGISTERED_MODEL,
    STORAGE_CREDENTIAL,
    EXTERNAL_LOCATION,
    CONNECTION,
    SERVICE_CREDENTIAL,
];

/// The descriptor of `kind`.
pub fn descriptor(kind: SecurableKind) -> &'static SecurableDescriptor {
    match kind {
        K::Metastore => &METASTORE,
        K::Catalog => &CATALOG,
        K::Schema => &SCHEMA,
        K::Table => &TABLE,
        K::View => &VIEW,
        K::Volume => &VOLUME,
        K::Function => &FUNCTION,
        K::RegisteredModel => &REGISTERED_MODEL,
        K::StorageCredential => &STORAGE_CREDENTIAL,
        K::ExternalLocation => &EXTERNAL_LOCATION,
        K::Connection => &CONNECTION,
        K::ServiceCredential => &SERVICE_CREDENTIAL,
    }
}

impl SecurableDescriptor {
    /// business-spec securables[].parent as the type name (`account` for the metastore).
    pub fn parent_name(&self) -> &'static str {
        self.parent.map_or("account", SecurableKind::as_str)
    }

    /// Whether the catalog serves this type yet (it has tuples).
    pub fn is_served(&self) -> bool {
        self.authz_type.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_descriptor_per_kind_in_order() {
        for (d, k) in DESCRIPTORS.iter().zip(SecurableKind::ALL) {
            assert_eq!(d.kind, k);
            assert_eq!(descriptor(k), d);
        }
    }

    #[test]
    fn privileges_are_the_inverse_of_applies_to() {
        for d in DESCRIPTORS {
            let expected: Vec<Privilege> = Privilege::ALL
                .into_iter()
                .filter(|p| p.applies_to().contains(&d.kind))
                .collect();
            assert_eq!(d.privileges, expected.as_slice(), "{}", d.kind.as_str());
        }
    }

    #[test]
    fn named_privileges_apply_to_their_type() {
        for d in DESCRIPTORS {
            for p in [d.browse, d.usage, d.read, d.write].into_iter().flatten() {
                assert!(
                    d.privileges.contains(&p),
                    "{}: {}",
                    d.kind.as_str(),
                    p.name()
                );
            }
            if let (Some(create), Some(parent)) = (d.create, d.parent) {
                let on = descriptor(parent);
                assert!(on.privileges.contains(&create), "{}", d.kind.as_str());
            }
        }
    }
}
