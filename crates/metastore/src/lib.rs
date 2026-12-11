//! Unity Catalog-compatible metastore with an Iceberg REST catalog (governance
//! plane, contracts/architecture.yaml#rollout.phase_1).
//!
//! Hexagonal layout: `domain` (pure rules) <- `application` (use cases over
//! `ports`) <- `adapters` (HTTP, Postgres, OpenFGA, STS, S3). `main.rs` is the
//! composition root.

pub mod adapters;
pub mod application;
pub mod config;
pub mod domain;
pub mod ports;
