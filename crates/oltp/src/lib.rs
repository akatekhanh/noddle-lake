//! Operational Postgres for database instances (business-spec oltp,
//! architecture.yaml ADR-014, components oltp_postgres and sync_worker).
//!
//! Layout (ports and adapters):
//! - `domain`: pure rules - names, LSNs, the DuckDB -> Postgres type map, the
//!   pgoutput decoder and the change-feed planner (no I/O).
//! - `ports`: `OltpProvider` (create, drop and connect to a database) and
//!   `OltpSession` (what jobs do inside one database).
//! - `adapters`: `static_server`, one admin connection to one Postgres server
//!   over the wire protocol only. It lives in the data plane; its connection
//!   settings never cross the agent stream (P-BOUNDARY-01).

pub mod adapters;
pub mod domain;
pub mod ports;
