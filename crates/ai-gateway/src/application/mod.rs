//! Use cases: calls to serving endpoints (`invoke`, trying entities in
//! `attempt`, with the bookkeeping every call ends with in `finish`),
//! vector index queries (`vector`), (phase 13) traces (`traces`) and
//! (phase 15) the SQL assistant (`assistant`) and (phase 16) Q&A spaces
//! (`qa`) and the managed MCP servers (`mcp`).

pub mod agents;
pub mod assistant;
mod attempt;
pub mod eval;
pub mod features;
mod finish;
pub mod invoke;
pub mod limiter;
pub mod mcp;
pub mod qa;
pub mod review;
pub mod traces;
pub mod vector;

use std::sync::Arc;

use crate::ports::{Authorizer, ControlPlane, LakeRows, PayloadLog, Provider, ProviderKeys};
use lake_query_gateway::application::gate::TokenGate;

/// Epoch milliseconds.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
/// A roll in 0..100 for the traffic split.
pub type Roll = Arc<dyn Fn() -> u8 + Send + Sync>;

/// The system clock (epoch milliseconds).
pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    })
}

/// A random roll (from a v4 UUID's random bits).
pub fn random_roll() -> Roll {
    Arc::new(|| u8::try_from(uuid::Uuid::new_v4().as_u128() % 100).unwrap_or(0))
}

/// What the invoke service is built from.
#[derive(Clone)]
pub struct Deps {
    /// Verifies data tokens and picks the account's OpenFGA store.
    pub gate: TokenGate,
    pub authorizer: Arc<dyn Authorizer>,
    pub control: Arc<dyn ControlPlane>,
    pub keys: Arc<dyn ProviderKeys>,
    pub provider: Arc<dyn Provider>,
    pub payloads: Arc<dyn PayloadLog>,
    /// Writes inference and trace rows to lake tables (phase 13).
    pub rows: Arc<dyn LakeRows>,
    pub clock: Clock,
    pub roll: Roll,
}
