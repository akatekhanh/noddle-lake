//! Phase-1 and phase-2 exit tests (contracts/architecture.yaml#rollout) and
//! the `lake-dev-bootstrap` / `lake-dev-pki` binaries.
//!
//! - `clients`: protocol adapters (SigV4, S3/STS/RustFS admin, metastore API,
//!   ClickHouse, the query gateway).
//! - `harness`: the shared fixture - settings, the metastore, agent and
//!   gateway processes, workers, and `Stack`, which tests use so they stay thin.

pub mod clients;
pub mod harness;
