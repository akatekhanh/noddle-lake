//! Data-plane agent (contracts/architecture.yaml#components.data_plane_agent).
//!
//! It dials OUT to the control plane's AgentControl stream over mutual TLS
//! (P-AGENT-01) and never listens on a port (P-BOUNDARY-01): the crate pulls
//! in tonic's client half only. Claimed jobs run in `lake-worker` processes;
//! serve copies (ADR-007) then load the exported snapshot into ClickHouse.
//! Only small summaries go back to the control plane: no row values, no
//! storage or serving-engine credentials.
//!
//! Layout (ports and adapters): `domain` and `application` are pure;
//! `adapters` holds the gRPC client, the worker process, ClickHouse, the
//! metastore and the local secret store.

pub mod adapters;
pub mod application;
pub mod config;
pub mod domain;
pub mod ports;
