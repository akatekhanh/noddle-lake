//! Use cases of the agent: decide what to claim (`dispatcher`) and run a
//! claimed job to an outcome (`executor`). Talks only to ports.

pub mod dispatcher;
pub mod executor;
mod oltp;
pub mod protocol;

#[cfg(test)]
mod oltp_tests;
#[cfg(test)]
mod tests;
