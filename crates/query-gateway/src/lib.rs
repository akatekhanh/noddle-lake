//! Query gateway (contracts/architecture.yaml#components.query_gateway,
//! data_paths.dashboard_query). The browser calls it directly with a data
//! token; it checks workspace membership with OpenFGA, asks the metastore's
//! policy layer (resolvePolicies, with the same token) for SELECT and the
//! caller's row filters and column masks, rewrites the query with them, then
//! runs it on ClickHouse as the workspace's read-only user. Rows go back without touching the control
//! plane, and no ClickHouse credential is ever in a response (AC-SERVE-01).
//!
//! Layout (ports and adapters): `domain` and `application` are pure;
//! `adapters` holds HTTP (axum), OpenFGA, the metastore and ClickHouse.

pub mod adapters;
pub mod application;
pub mod config;
pub mod domain;
pub mod ports;
