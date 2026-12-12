//! Unity Catalog, the governance plane's catalog context
//! (contracts/architecture.yaml code_structure.modules): the securable
//! registry, three-level names, the privilege matrix, ownership, grants and
//! effective permissions, workspace bindings, row filters and column masks,
//! the system catalog rules, credential scoping, Iceberg REST semantics, and
//! the access-path decision every catalog service goes through
//! (code_structure.catalog_access).
//!
//! Domain, ports and application only: no HTTP, SQL, authorization-store or
//! S3 client (tests/test_spec.py::test_shared_crates_stay_pure). The
//! metastore crate implements the ports and serves the services.

pub mod application;
pub mod domain;
pub mod ports;
