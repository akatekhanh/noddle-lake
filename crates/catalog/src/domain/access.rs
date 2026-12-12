//! The catalog_access decision (architecture.yaml code_structure.catalog_access):
//! every way anything reaches catalog data or metadata is one AccessPath, and
//! one function turns (access path, securable type, engine) into the checks to
//! make, the policies that apply and the credential scope to issue, or a
//! refusal. The application enforces the decision through the guard of the
//! operation (P-AUTHZ-01, P-AUTHZ-02); a new access path is one variant here
//! and its tests.

use lake_kernel::domain::DomainError;

use super::descriptor::{On, SecurableDescriptor, descriptor};
use super::{Privilege, SecurableKind};

/// One way of reaching catalog data or metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessPath {
    /// See one object's metadata (browse_metadata): READ METADATA, or BROWSE
    /// on a catalog, with no usage on its parents.
    BrowseMetadata,
    /// Open a container with its usage privilege (USE CATALOG, USE SCHEMA):
    /// the "usage on parents" of read_table, which Iceberg REST keeps for
    /// its namespaces and table listings.
    UseContainer,
    /// Read a table's rows (read_table).
    ReadTable,
    /// Change a table's data or metadata (write_table); on a registered
    /// model, add a version (its write privilege).
    WriteTable,
    /// Storage credentials for a table's data: the read or write path plus
    /// what an external engine needs (external_engine_credentials).
    ExternalEngineCredentials { write: bool },
    /// read_volume (phase 9).
    ReadVolume,
    /// write_volume (phase 9).
    WriteVolume,
    /// path_files (phase 9).
    PathFiles,
    /// execute_function (phase 9).
    ExecuteFunction,
    /// execute_model (phase 9).
    ExecuteModel,
    /// use_connection (phase 9).
    UseConnection,
    /// Grant, transfer, bind, set policies, drop: MANAGE or ownership, never data (manage).
    Manage,
    /// Create a child of this type in the securable asked about.
    Create(SecurableKind),
}

impl AccessPath {
    /// The catalog_access.paths id the path belongs to; None for creation,
    /// which the contract does not list as a path.
    pub fn contract_id(self) -> Option<&'static str> {
        Some(match self {
            AccessPath::BrowseMetadata => "browse_metadata",
            AccessPath::ReadTable | AccessPath::UseContainer => "read_table",
            AccessPath::WriteTable => "write_table",
            AccessPath::ExternalEngineCredentials { .. } => "external_engine_credentials",
            AccessPath::ReadVolume => "read_volume",
            AccessPath::WriteVolume => "write_volume",
            AccessPath::PathFiles => "path_files",
            AccessPath::ExecuteFunction => "execute_function",
            AccessPath::ExecuteModel => "execute_model",
            AccessPath::UseConnection => "use_connection",
            AccessPath::Manage => "manage",
            AccessPath::Create(_) => return None,
        })
    }
}

/// Who reaches the data (identity.rules): an engine the platform runs, or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Internal,
    External,
}

/// One question to the decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessRequest {
    pub path: AccessPath,
    pub securable: SecurableKind,
    pub engine: Engine,
}

/// One check the caller must pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub privilege: Privilege,
    pub on: On,
    /// Made only for external engines (x-authz `when external`).
    pub external_only: bool,
}

/// How row filters and column masks bear on the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyRule {
    /// The path reaches no rows.
    None,
    /// Rows are read through the platform; policies apply as a query rewrite.
    Rewrite,
    /// Storage credentials only when the table has no policy at all.
    CredentialsWhenAbsent,
    /// Storage credentials only when every policy is inert for the caller.
    CredentialsWhenInert,
}

/// What storage credentials the path may issue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialScope {
    None,
    Read,
    ReadWrite,
}

/// The answer: checks in order, the policy rule and the credential scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub requirements: Vec<Requirement>,
    pub policies: PolicyRule,
    pub credentials: CredentialScope,
}

impl Decision {
    fn checks(requirements: Vec<Requirement>) -> Self {
        Decision {
            requirements,
            policies: PolicyRule::None,
            credentials: CredentialScope::None,
        }
    }
}

fn on_itself(privilege: Privilege) -> Requirement {
    Requirement {
        privilege,
        on: On::Itself,
        external_only: false,
    }
}

fn refused(request: &AccessRequest, why: &str) -> DomainError {
    DomainError::Invalid(format!(
        "{:?} on a {} {why}",
        request.path,
        request.securable.as_str()
    ))
}

/// Decide one access request; a path that is not served yet, or does not
/// apply to the securable type, is refused.
pub fn decide(request: &AccessRequest) -> Result<Decision, DomainError> {
    let d = descriptor(request.securable);
    if !d.is_served() {
        return Err(refused(request, "is not served yet"));
    }
    let needs = |p: Option<Privilege>| p.ok_or_else(|| refused(request, "does not apply"));
    match request.path {
        AccessPath::BrowseMetadata => browse(d, request),
        AccessPath::UseContainer => Ok(Decision::checks(vec![on_itself(needs(d.usage)?)])),
        AccessPath::ReadTable => {
            let mut decision = Decision::checks(vec![on_itself(needs(d.read)?)]);
            decision.policies = PolicyRule::Rewrite;
            Ok(decision)
        }
        AccessPath::WriteTable => Ok(Decision::checks(vec![on_itself(needs(d.write)?)])),
        AccessPath::ExternalEngineCredentials { write } => credentials(d, request, write),
        AccessPath::Manage => Ok(Decision::checks(vec![on_itself(Privilege::Manage)])),
        AccessPath::Create(child) => create(request, child),
        AccessPath::ReadVolume => files(d, request, false),
        AccessPath::WriteVolume => files(d, request, true),
        AccessPath::PathFiles => path_files(d, request),
        AccessPath::ExecuteFunction => use_of(d, request, SecurableKind::Function, d.read),
        AccessPath::ExecuteModel => use_of(d, request, SecurableKind::RegisteredModel, d.read),
        AccessPath::UseConnection => use_of(d, request, SecurableKind::Connection, d.usage),
    }
}

/// execute_function, execute_model, use_connection: one privilege on the
/// object itself (its ancestors' usage is part of the model's can_*).
fn use_of(
    d: &SecurableDescriptor,
    request: &AccessRequest,
    only: SecurableKind,
    privilege: Option<Privilege>,
) -> Result<Decision, DomainError> {
    match privilege.filter(|_| d.kind == only) {
        Some(p) => Ok(Decision::checks(vec![on_itself(p)])),
        None => Err(refused(request, "does not apply")),
    }
}

/// read_volume / write_volume: READ VOLUME (+ WRITE VOLUME); an external
/// engine also needs EXTERNAL USE SCHEMA on the volume's schema. Files are
/// reached with path credentials; volumes take no row policies.
fn files(
    d: &SecurableDescriptor,
    request: &AccessRequest,
    write: bool,
) -> Result<Decision, DomainError> {
    if d.kind != SecurableKind::Volume {
        return Err(refused(request, "does not apply"));
    }
    let mut decision = credentials(d, request, write)?;
    decision.policies = PolicyRule::None;
    Ok(decision)
}

/// path_files: READ FILES on an external location or storage credential;
/// an external engine also needs EXTERNAL USE LOCATION on a location.
fn path_files(d: &SecurableDescriptor, request: &AccessRequest) -> Result<Decision, DomainError> {
    let read = d.read.filter(|p| *p == Privilege::ReadFiles);
    let Some(read) = read else {
        return Err(refused(request, "does not apply"));
    };
    let mut requirements = vec![on_itself(read)];
    if let Some((external, On::Itself)) = d.external_use {
        requirements.push(Requirement {
            privilege: external,
            on: On::Itself,
            external_only: true,
        });
    }
    Ok(Decision {
        requirements,
        policies: PolicyRule::None,
        credentials: CredentialScope::Read,
    })
}

/// The metastore's metadata is open to any authenticated caller.
fn browse(d: &SecurableDescriptor, request: &AccessRequest) -> Result<Decision, DomainError> {
    match (d.browse, d.kind) {
        (Some(p), _) => Ok(Decision::checks(vec![on_itself(p)])),
        (None, SecurableKind::Metastore) => Ok(Decision::checks(vec![])),
        (None, _) => Err(refused(request, "does not apply")),
    }
}

fn credentials(
    d: &SecurableDescriptor,
    request: &AccessRequest,
    write: bool,
) -> Result<Decision, DomainError> {
    let (Some(read), Some((external, on))) = (d.read, d.external_use) else {
        return Err(refused(request, "does not apply"));
    };
    let mut requirements = vec![on_itself(read)];
    if write {
        let write = d.write.ok_or_else(|| refused(request, "does not apply"))?;
        requirements.push(on_itself(write));
    }
    requirements.push(Requirement {
        privilege: external,
        on,
        external_only: true,
    });
    Ok(Decision {
        requirements,
        policies: match request.engine {
            Engine::External => PolicyRule::CredentialsWhenAbsent,
            Engine::Internal => PolicyRule::CredentialsWhenInert,
        },
        credentials: if write {
            CredentialScope::ReadWrite
        } else {
            CredentialScope::Read
        },
    })
}

/// The child type's create privilege on its parent; a child with data an
/// external creator gets credentials for also needs the external-use
/// privilege the parent carries.
fn create(request: &AccessRequest, child: SecurableKind) -> Result<Decision, DomainError> {
    let c = descriptor(child);
    if !c.is_served() {
        return Err(refused(request, "is not served yet"));
    }
    let Some(privilege) = c.create.filter(|_| c.parent == Some(request.securable)) else {
        return Err(refused(request, "does not apply"));
    };
    let mut requirements = vec![on_itself(privilege)];
    // Only creating a table hands an external creator credentials
    // (icebergCreateTable); a volume's files are reached by read_volume.
    if let (SecurableKind::Table, Some((external, On::Parent))) = (child, c.external_use) {
        requirements.push(Requirement {
            privilege: external,
            on: On::Itself,
            external_only: true,
        });
    }
    Ok(Decision::checks(requirements))
}

#[cfg(test)]
mod tests {
    use super::*;
    use SecurableKind as K;

    fn ask(path: AccessPath, securable: SecurableKind) -> Result<Decision, DomainError> {
        decide(&AccessRequest {
            path,
            securable,
            engine: Engine::External,
        })
    }

    fn privileges(d: &Decision) -> Vec<(&'static str, On, bool)> {
        d.requirements
            .iter()
            .map(|r| (r.privilege.name(), r.on, r.external_only))
            .collect()
    }

    #[test]
    fn browse_names_browse_or_read_metadata_and_never_usage() {
        let d = ask(AccessPath::BrowseMetadata, K::Catalog).unwrap();
        assert_eq!(privileges(&d), vec![("BROWSE", On::Itself, false)]);
        // listSchemas / getSchema / listTables follow BROWSE semantics:
        // READ METADATA on the schema, no USE CATALOG or USE SCHEMA.
        let d = ask(AccessPath::BrowseMetadata, K::Schema).unwrap();
        assert_eq!(privileges(&d), vec![("READ METADATA", On::Itself, false)]);
        let d = ask(AccessPath::BrowseMetadata, K::Table).unwrap();
        assert_eq!(privileges(&d), vec![("READ METADATA", On::Itself, false)]);
        let d = ask(AccessPath::ReadTable, K::Table).unwrap();
        assert_eq!(privileges(&d), vec![("SELECT", On::Itself, false)]);
    }

    #[test]
    fn use_container_names_the_usage_privilege() {
        let d = ask(AccessPath::UseContainer, K::Catalog).unwrap();
        assert_eq!(privileges(&d), vec![("USE CATALOG", On::Itself, false)]);
        let d = ask(AccessPath::UseContainer, K::Schema).unwrap();
        assert_eq!(privileges(&d), vec![("USE SCHEMA", On::Itself, false)]);
        assert!(
            ask(AccessPath::BrowseMetadata, K::Metastore)
                .unwrap()
                .requirements
                .is_empty()
        );
        assert!(ask(AccessPath::UseContainer, K::Table).is_err());
    }

    #[test]
    fn credentials_add_external_use_on_the_schema() {
        let d = ask(
            AccessPath::ExternalEngineCredentials { write: true },
            K::Table,
        )
        .unwrap();
        assert_eq!(
            privileges(&d),
            vec![
                ("SELECT", On::Itself, false),
                ("MODIFY", On::Itself, false),
                ("EXTERNAL USE SCHEMA", On::Parent, true),
            ]
        );
        assert_eq!(d.policies, PolicyRule::CredentialsWhenAbsent);
        assert_eq!(d.credentials, CredentialScope::ReadWrite);
        let internal = decide(&AccessRequest {
            path: AccessPath::ExternalEngineCredentials { write: false },
            securable: K::Table,
            engine: Engine::Internal,
        })
        .unwrap();
        assert_eq!(internal.policies, PolicyRule::CredentialsWhenInert);
        assert_eq!(internal.credentials, CredentialScope::Read);
    }

    #[test]
    fn creation_checks_the_parent() {
        let d = ask(AccessPath::Create(K::Table), K::Schema).unwrap();
        assert_eq!(
            privileges(&d),
            vec![
                ("CREATE TABLE", On::Itself, false),
                ("EXTERNAL USE SCHEMA", On::Itself, true),
            ]
        );
        let d = ask(AccessPath::Create(K::Catalog), K::Metastore).unwrap();
        assert_eq!(privileges(&d), vec![("CREATE CATALOG", On::Itself, false)]);
        assert!(ask(AccessPath::Create(K::Table), K::Catalog).is_err());
        let d = ask(AccessPath::Create(K::Volume), K::Schema).unwrap();
        assert_eq!(privileges(&d), vec![("CREATE VOLUME", On::Itself, false)]);
        let d = ask(AccessPath::Create(K::ServiceCredential), K::Metastore).unwrap();
        assert_eq!(
            privileges(&d),
            vec![("CREATE SERVICE CREDENTIAL", On::Itself, false)]
        );
    }

    #[test]
    fn phase_nine_paths_decide_on_their_own_types_only() {
        let d = ask(AccessPath::WriteVolume, K::Volume).unwrap();
        assert_eq!(
            privileges(&d),
            vec![
                ("READ VOLUME", On::Itself, false),
                ("WRITE VOLUME", On::Itself, false),
                ("EXTERNAL USE SCHEMA", On::Parent, true),
            ]
        );
        assert_eq!(d.credentials, CredentialScope::ReadWrite);
        assert_eq!(d.policies, PolicyRule::None);
        let d = ask(AccessPath::PathFiles, K::ExternalLocation).unwrap();
        assert_eq!(
            privileges(&d),
            vec![
                ("READ FILES", On::Itself, false),
                ("EXTERNAL USE LOCATION", On::Itself, true),
            ]
        );
        let d = ask(AccessPath::PathFiles, K::StorageCredential).unwrap();
        assert_eq!(privileges(&d), vec![("READ FILES", On::Itself, false)]);
        let d = ask(AccessPath::ExecuteFunction, K::Function).unwrap();
        assert_eq!(privileges(&d), vec![("EXECUTE", On::Itself, false)]);
        let d = ask(AccessPath::ExecuteModel, K::RegisteredModel).unwrap();
        assert_eq!(privileges(&d), vec![("EXECUTE", On::Itself, false)]);
        let d = ask(AccessPath::UseConnection, K::Connection).unwrap();
        assert_eq!(privileges(&d), vec![("USE CONNECTION", On::Itself, false)]);
        let d = ask(AccessPath::BrowseMetadata, K::Volume).unwrap();
        assert_eq!(privileges(&d), vec![("READ METADATA", On::Itself, false)]);
        for path in [
            AccessPath::ReadVolume,
            AccessPath::WriteVolume,
            AccessPath::PathFiles,
            AccessPath::ExecuteFunction,
            AccessPath::ExecuteModel,
            AccessPath::UseConnection,
        ] {
            assert!(ask(path, K::Table).is_err(), "{path:?}");
        }
        assert!(ask(AccessPath::ReadTable, K::Connection).is_err());
    }
}
