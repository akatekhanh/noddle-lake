//! The governance plane's shared kernel (contracts/architecture.yaml
//! code_structure.modules): who is calling and for which tenant, names,
//! the error kinds of business-spec errors, relation tuples, and the ports
//! every context needs - the unit of work, the authorizer, the tuple
//! outbox, the clock and id generation - plus the guard that enforces an
//! operation's declared checks (P-AUTHZ-02).
//!
//! Pure: no framework, database, authorization-store or HTTP crate
//! (tests/test_spec.py::test_shared_crates_stay_pure).

pub mod application;
pub mod domain;
pub mod ports;
