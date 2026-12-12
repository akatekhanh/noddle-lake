//! One module per external system.

pub mod ai_gateway;
pub mod backups;
pub mod clickhouse;
pub mod control;
pub mod faults;
pub mod kafka;
pub mod metastore;
pub mod payload_spool;
pub mod proxy;
pub mod secrets;
pub mod statement_log;
pub mod storage;
pub mod worker;
