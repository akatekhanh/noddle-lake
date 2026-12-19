//! Use cases of the agent: decide what to claim (`dispatcher`) and run a
//! claimed job to an outcome (`executor`). Talks only to ports.

mod ai_sql;
pub mod dispatcher;
mod evaluation;
pub mod executor;
mod gateway_log;
mod oltp;
mod oltp_daily;
pub mod protocol;
pub mod purge;
mod query_log;
mod stream_ingest;
mod vector_sync;

#[cfg(test)]
mod ai_tests;
#[cfg(test)]
mod oltp_tests;
#[cfg(test)]
mod purge_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod system_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vector_tests;
