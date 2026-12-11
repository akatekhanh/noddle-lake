//! Adapters: each external system behind a port (HTTP and the agent stream
//! in; Postgres, OpenFGA, STS and S3 out; HMAC token signing). In hybrid,
//! `signed_grant` and `grpc::agent_relay` replace STS and S3.

pub mod grpc;
pub mod http;
pub mod openfga;
pub mod postgres;
pub mod s3;
pub mod signed_grant;
mod sigv4;
pub mod sts;
pub mod tokens;
