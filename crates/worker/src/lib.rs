//! DuckDB job worker (phase 1). See contracts/architecture.yaml
//! #components.duckdb_worker, ADR-006 and risks R-02 / R-08.
//!
//! Layout (ports and adapters): the pure core is `config`, `catalog`, `export`,
//! `session::lockdown`, `session::plan`, `retry` and `runner::classify`;
//! DuckDB is the adapter in `session` and `runner`; results leave through an
//! `output::ResultSink`. `ai_sql` adds the AI functions (phase 14) to any
//! DuckDB connection of the data plane; `evaluation` runs evaluation jobs
//! (phase 17).

pub mod ai_sql;
pub mod catalog;
pub mod config;
pub mod evaluation;
pub mod export;
pub mod federation;
pub mod output;
pub mod retry;
pub mod runner;
pub mod session;
pub mod sql;
