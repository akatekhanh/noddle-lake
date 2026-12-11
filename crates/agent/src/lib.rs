//! Data-plane agent (contracts/architecture.yaml#components.data_plane_agent).
//!
//! It dials OUT to the control plane's AgentControl stream over mutual TLS
//! (P-AGENT-01) and never listens on a non-loopback address
//! (P-BOUNDARY-01): the crate pulls in tonic's client half only, and its one
//! listener, the hybrid catalog proxy, binds 127.0.0.1. Claimed jobs run in
//! `lake-worker` processes; serve copies (ADR-007) then load the exported
//! snapshot into ClickHouse. Only small summaries go back to the control
//! plane: no row values, no storage or serving-engine credentials. In hybrid
//! the agent mints storage credentials from grants the control plane signed
//! and writes the Iceberg metadata files it relays (AC-HYB-01).
//!
//! Layout (ports and adapters): `domain` and `application` are pure;
//! `adapters` holds the gRPC client, the worker process, ClickHouse, the
//! metastore, the local secret store, and in hybrid the catalog proxy and
//! object storage.

pub mod adapters;
pub mod application;
pub mod config;
pub mod domain;
pub mod ports;
