//! Pure domain: value objects, entities and rules from contracts/business-spec.yaml.
//! No I/O, no async, no framework crates (guarded by tests/layering.rs).

pub mod error;
pub mod job;
pub mod names;
pub mod principal;
pub mod privilege;
pub mod securable;
pub mod tuple;

pub use error::DomainError;
pub use job::{Job, JobKind, JobStatus};
pub use names::{Name, SchemaFullName, TableFullName};
pub use principal::{Principal, Tenant};
pub use privilege::{AclLevel, Grant, PermissionsChange, Privilege, PrivilegeAssignment};
pub use securable::{
    AuthzKind, Catalog, Metastore, Schema, SecurableKind, StorageLayout, Table, TableState,
};
pub use tuple::{RelationTuple, TupleOp};
