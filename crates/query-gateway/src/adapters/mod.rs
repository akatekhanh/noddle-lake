//! Adapters: HTTP (axum), OpenFGA, the metastore (policies and the gateway
//! channel), ClickHouse, the DuckDB warehouse engine, the statement log,
//! operational Postgres logins and the encrypted secret store.

pub mod clickhouse;
pub mod control;
pub mod cors;
pub mod duckdb;
mod duckdb_value;
pub mod history_file;
pub mod http;
pub mod http_secrets;
pub mod http_statements;
pub mod metastore;
pub mod oltp_logins;
pub mod openfga;
pub mod secret_files;
