//! Adapters: each external system behind a port (HTTP and the agent stream
//! in; Postgres, OpenFGA, STS and S3 out; HMAC token signing; a byoc
//! deployment's pull from the platform). For hybrid accounts,
//! `signed_grant` and `grpc::agent_relay` replace STS and S3, chosen per
//! account by `storage_router`.

pub mod billing_config;
pub mod grpc;
pub mod http;
pub mod identity_provider;
pub mod openfga;
pub mod payments;
pub mod platform_link;
pub mod postgres;
pub mod purge_wiring;
pub mod s3;
pub mod signed_grant;
mod sigv4;
pub mod storage_router;
pub mod sts;
pub mod timezone;
pub mod tokens;
pub mod workspace_purge;
