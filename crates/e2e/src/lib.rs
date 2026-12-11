//! Phase-1 exit tests (contracts/architecture.yaml#rollout.phase_1) and the
//! `lake-dev-bootstrap` binary.
//!
//! - `clients`: protocol adapters (SigV4, S3/STS/RustFS admin, metastore API).
//! - `harness`: the shared fixture - settings, the metastore process, worker
//!   processes, and `Stack`, which tests use so they stay thin.

pub mod clients;
pub mod harness;
