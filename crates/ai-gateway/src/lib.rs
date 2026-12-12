//! AI gateway (contracts/architecture.yaml#components.ai_gateway, ADR-026).
//! It runs in the workspace's data plane. Callers send their data token;
//! the gateway asks the control plane for the endpoint (or index) they
//! name, checks CAN_QUERY (or table SELECT) with OpenFGA, applies rate
//! limits and guardrails, and calls the external model with the key kept in
//! the data plane (bring your own key). Prompts, completions and keys never
//! reach the control plane: only usage counts do (M1).
//!
//! Layout (ports and adapters): `domain` and `application` are pure;
//! `adapters` holds HTTP (axum), the control channel, providers, the key
//! store and the payload log.

pub mod adapters;
pub mod application;
pub mod config;
pub mod domain;
pub mod ports;
