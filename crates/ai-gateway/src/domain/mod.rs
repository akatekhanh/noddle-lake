//! Pure rules of the AI gateway: endpoint configuration, traffic routing,
//! rate limits, guardrails, usage counting, key redaction, vector search,
//! (phase 13) OpenTelemetry spans and inference table rows, and (phase 15)
//! the SQL assistant's grounding, prompts and answers, and (phase 16) Q&A
//! spaces' conversations, trusted query matching and prompts and the MCP
//! servers' protocol, tools and results (`mcp`), and (phase 17) agents'
//! definitions, conversations and spans (`agents`), evaluation scorers and
//! judges (`eval`) and review labels (`review`).

pub mod agents;
pub mod assistant;
pub mod config;
pub mod error;
pub mod eval;
pub mod features;
pub mod guardrails;
pub mod limit;
pub mod mcp;
pub mod otlp;
pub mod qa;
pub mod redact;
pub mod review;
pub mod routing;
pub mod rows;
pub mod traces;
pub mod usage;
pub mod vector;

pub use error::AiError;
