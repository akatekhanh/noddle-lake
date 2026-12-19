//! Use cases: the serving query (runServingQuery), warehouse statements
//! (executeStatement and friends) and database credentials.

pub mod credentials;
pub mod federation;
pub mod foreign_sync;
pub mod gate;
pub mod instance_reads;
mod metric_views;
pub mod query;
mod run;
pub mod secret_sweep;
pub mod secrets;
pub mod statements;

#[cfg(test)]
mod secret_tests;
#[cfg(test)]
mod statement_tests;
#[cfg(test)]
mod tests;
