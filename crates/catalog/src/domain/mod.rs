//! Pure catalog domain: value objects, entities and rules from
//! contracts/business-spec.yaml. No I/O, no async, no framework crates
//! (guarded by tests/test_spec.py P-LAYER-01).

pub mod access;
pub mod agent;
pub mod binding;
pub mod descriptor;
pub mod effective;
pub mod feature_spec;
pub mod foreign;
pub mod kafka;
pub mod metric_view;
pub mod monitor;
pub mod names;
pub mod objects;
pub mod orphan;
pub mod policy;
pub mod privilege;
pub mod securable;
pub mod system;

pub use access::{
    AccessPath, AccessRequest, CredentialScope, Decision, Engine, PolicyRule, Requirement,
};
pub use binding::{BindingType, CatalogBinding, IsolationMode};
pub use descriptor::{On, SecurableDescriptor, descriptor};
pub use names::{SchemaFullName, TableFullName};
pub use objects::{ModelVersion, ObjectSpec, Parent, UcObject};
pub use orphan::{LeftBehind, StorageOrphan};
pub use policy::{CompiledPolicies, Policy, PolicyExpr, TablePolicies};
pub use privilege::{Privilege, privilege_change};
pub use securable::{Catalog, Metastore, Schema, SecurableKind, StorageLayout, Table, TableState};
