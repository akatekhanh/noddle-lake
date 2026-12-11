//! Use cases of the agent: decide what to claim (`dispatcher`) and run a
//! claimed job to an outcome (`executor`). Talks only to ports.

pub mod dispatcher;
pub mod executor;
pub mod protocol;

#[cfg(test)]
mod tests;
