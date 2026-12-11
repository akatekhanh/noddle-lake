//! Adapters: each external system behind a port (HTTP in; Postgres, OpenFGA,
//! STS and S3 out).

pub mod http;
pub mod openfga;
pub mod postgres;
pub mod s3;
mod sigv4;
pub mod sts;
