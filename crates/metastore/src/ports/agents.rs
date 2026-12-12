//! The agents connected to the agent stream, as the application reads them
//! (getDataPlanes). The stream server keeps the list; health only.

use crate::domain::ConnectedAgent;

pub trait AgentDirectory: Send + Sync {
    /// Every open agent stream, ordered by agent id then connection time.
    fn connected(&self) -> Vec<ConnectedAgent>;

    /// Close every open stream of `identity` at once (a revoked agent,
    /// R-11). The session ends with PERMISSION_DENIED.
    fn disconnect(&self, _identity: &str) {}
}
