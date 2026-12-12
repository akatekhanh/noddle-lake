//! Adapters: HTTP (axum), the control plane's AI channel, OpenAI-compatible
//! providers (reqwest), the file-backed provider keys and payload log.

pub mod control;
pub mod http;
pub mod keys;
pub mod payload;
pub mod provider;
