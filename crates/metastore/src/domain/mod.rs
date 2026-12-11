//! Pure domain: value objects, entities and rules from contracts/business-spec.yaml.
//! No I/O, no async, no framework crates (guarded by tests/test_spec.py P-LAYER-01).

pub mod data_plane;
pub mod effective;
pub mod error;
pub mod group;
pub mod job;
pub mod job_view;
pub mod mart;
pub mod names;
pub mod oltp;
pub mod policy;
pub mod principal;
pub mod privilege;
pub mod securable;
pub mod token;
pub mod tuple;
pub mod workspace;

pub use data_plane::{ConnectedAgent, DeploymentMode};
pub use error::DomainError;
pub use group::{Group, GroupChange, MembershipDiff};
pub use job::{Job, JobKind, JobStatus, NewJob};
pub use job_view::{Held, JobKey, JobQuery, JobView};
pub use mart::Mart;
pub use names::{Name, PrincipalName, SchemaFullName, TableFullName};
pub use oltp::{
    ChangeFeed, CleanupTarget, DatabaseInstance, InstanceLevel, InstanceState, OltpCleanup,
    SyncMode, SyncedTable,
};
pub use policy::{CompiledPolicies, Policy, PolicyExpr, TablePolicies};
pub use principal::{Principal, Tenant};
pub use privilege::{AclLevel, Grant, PermissionsChange, Privilege, PrivilegeAssignment};
pub use securable::{
    AuthzKind, Catalog, Metastore, Schema, SecurableKind, StorageLayout, Table, TableState,
};
pub use token::{DataTokenClaims, JobTokenClaims};
pub use tuple::{RelationTuple, TupleOp};
pub use workspace::{AdminLevel, BindingType, CatalogBinding, IsolationMode, Workspace};
