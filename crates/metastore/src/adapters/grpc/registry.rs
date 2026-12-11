//! Agents connected to this server's agent stream, one entry per open
//! stream (an agent may hold several). Read by getDataPlanes through the
//! AgentDirectory port; health only - never job specs or data.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use chrono::Utc;

use crate::domain::ConnectedAgent;
use crate::ports::AgentDirectory;

#[derive(Default)]
pub struct AgentRegistry {
    next: AtomicU64,
    streams: Mutex<BTreeMap<u64, ConnectedAgent>>,
}

/// What an agent says about itself in Hello.
pub(super) struct Introduction<'a> {
    pub agent_id: &'a str,
    pub version: &'a str,
    pub capabilities: &'a [String],
    pub free_slots: u32,
}

impl AgentRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut BTreeMap<u64, ConnectedAgent>) -> T) -> T {
        f(&mut self.streams.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A stream said Hello; returns its slot.
    pub(super) fn join(&self, intro: &Introduction<'_>) -> u64 {
        let slot = self.next.fetch_add(1, Ordering::Relaxed);
        let agent = ConnectedAgent {
            agent_id: intro.agent_id.to_string(),
            version: intro.version.to_string(),
            capabilities: intro.capabilities.to_vec(),
            connected_at: Utc::now(),
            last_heartbeat_at: None,
            free_slots: intro.free_slots,
            running_jobs: 0,
        };
        self.with(|m| m.insert(slot, agent));
        slot
    }

    /// A later Hello on the same stream.
    pub(super) fn reintroduce(&self, slot: u64, intro: &Introduction<'_>) {
        self.with(|m| {
            if let Some(a) = m.get_mut(&slot) {
                a.version = intro.version.to_string();
                a.capabilities = intro.capabilities.to_vec();
                a.free_slots = intro.free_slots;
            }
        });
    }

    /// Current load of a stream; `heartbeat` stamps last_heartbeat_at.
    pub(super) fn report(&self, slot: u64, free_slots: u32, running_jobs: u32, heartbeat: bool) {
        self.with(|m| {
            if let Some(a) = m.get_mut(&slot) {
                a.free_slots = free_slots;
                a.running_jobs = running_jobs;
                if heartbeat {
                    a.last_heartbeat_at = Some(Utc::now());
                }
            }
        });
    }

    pub(super) fn leave(&self, slot: u64) {
        self.with(|m| m.remove(&slot));
    }
}

impl AgentDirectory for AgentRegistry {
    fn connected(&self) -> Vec<ConnectedAgent> {
        let mut agents: Vec<ConnectedAgent> = self.with(|m| m.values().cloned().collect());
        agents.sort_by(|a, b| (&a.agent_id, a.connected_at).cmp(&(&b.agent_id, b.connected_at)));
        agents
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_come_and_go() {
        let r = AgentRegistry::new();
        let caps = vec!["duckdb".to_string()];
        let intro = |id| Introduction {
            agent_id: id,
            version: "1.0",
            capabilities: &caps,
            free_slots: 2,
        };
        let b = r.join(&intro("b"));
        let a = r.join(&intro("a"));
        r.report(a, 1, 1, true);
        let ids: Vec<_> = r.connected().into_iter().map(|x| x.agent_id).collect();
        assert_eq!(ids, ["a", "b"]);
        let first = &r.connected()[0];
        assert_eq!((first.free_slots, first.running_jobs), (1, 1));
        assert!(first.last_heartbeat_at.is_some());
        r.leave(b);
        assert_eq!(r.connected().len(), 1);
    }
}
