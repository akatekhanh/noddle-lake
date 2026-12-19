//! Adapters: HTTP (axum), the control plane's AI channel, OpenAI-compatible
//! providers (reqwest), the file-backed provider keys and payload log,
//! (phase 13) the lake table writer of inference and trace rows, and (phase
//! 15) the SQL assistant's catalog reads (`catalog`, `http_assistant`) and
//! (phase 16) Q&A spaces' session, conversation files and HTTP
//! (`qa_channel`, `qa_store`, `http_qa`) and the managed MCP servers'
//! HTTP and backend (`http_mcp`, `mcp_backend`, `mcp_config`, `mcp_wire`),
//! and (phase 17) agents' tools over the MCP service (`agent_tools`), the
//! review and dataset sessions (`review_channel`) and their HTTP
//! (`http_agents`).

pub mod agent_tools;
pub mod catalog;
pub mod control;
pub mod features;
pub mod http;
pub mod http_agents;
mod http_assistant;
pub mod http_mcp;
mod http_qa;
mod http_traces;
pub mod keys;
pub mod lake_rows;
pub mod mcp_backend;
mod mcp_config;
mod mcp_wire;
pub mod payload;
pub mod provider;
pub mod qa_channel;
pub mod qa_store;
mod review_channel;
