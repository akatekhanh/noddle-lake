//! Pure types every context shares. No I/O, no async.

pub mod acl;
pub mod admin;
pub mod error;
pub mod names;
pub mod principal;
pub mod tuple;

pub use acl::{Grant, PermissionsChange, PrivilegeAssignment};
pub use admin::AdminLevel;
pub use error::DomainError;
pub use names::{Name, PrincipalName};
pub use principal::{Principal, Tenant};
pub use tuple::{AuthzKind, RelationTuple, TupleOp};
