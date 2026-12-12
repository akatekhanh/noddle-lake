//! Pure rules of the AI gateway: endpoint configuration, traffic routing,
//! rate limits, guardrails, usage counting, key redaction and vector search.

pub mod config;
pub mod error;
pub mod guardrails;
pub mod limit;
pub mod redact;
pub mod routing;
pub mod usage;
pub mod vector;

pub use error::AiError;
