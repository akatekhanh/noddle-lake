//! Hybrid MetadataStore: the metastore holds no storage credential, so it
//! relays Iceberg metadata file writes and reads to a connected agent over
//! the stream that agent opened (contracts/agent.proto WriteMetadata /
//! ReadMetadata). Nothing here dials out. Only M1 travels: the Iceberg
//! table metadata JSON, never manifests or column statistics. A request goes
//! only to an agent of the calling workspace's data plane (R-11).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tonic::Status;

use super::proto::control_message::Body as Out;
use super::proto::{ControlMessage, MetadataRead, MetadataWritten, ReadMetadata, WriteMetadata};
use crate::ports::DataPlaneStore;
use lake_catalog::ports::MetadataStore;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

/// Hello capability of an agent that serves the relay.
pub const RELAY_CAPABILITY: &str = "metadata_relay";

type Outbound = mpsc::Sender<Result<ControlMessage, Status>>;

/// An agent's answer to one relayed request.
#[derive(Debug)]
enum Reply {
    Written { error: String },
    Read { content: Vec<u8>, error: String },
}

struct Connected {
    slot: u64,
    agent: String,
    out: Outbound,
}

pub struct AgentRelay {
    agents: Mutex<Vec<Connected>>,
    pending: Mutex<HashMap<String, oneshot::Sender<Reply>>>,
    next: AtomicU64,
    timeout: Duration,
    /// Which agents serve a workspace; None (tests) relays through any.
    planes: Option<Arc<dyn DataPlaneStore>>,
}

/// Keys that would mean manifest content or column statistics (M2).
const M2_KEYS: &[&str] = &[
    "lower_bounds",
    "upper_bounds",
    "lower-bounds",
    "upper-bounds",
    "value_counts",
    "value-counts",
    "null_value_counts",
    "null-value-counts",
    "nan_value_counts",
    "nan-value-counts",
    "column_sizes",
    "column-sizes",
    "data_file",
    "data-file",
    "partition-values",
];

/// True when `content` is Iceberg table metadata JSON (M1) and carries no
/// manifest entry or column statistic (M2).
pub fn is_m1_metadata(content: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(content) else {
        return false;
    };
    let is_table_metadata = value.get("format-version").is_some()
        && value.get("table-uuid").is_some()
        && value.get("location").is_some();
    is_table_metadata && !has_m2_key(&value)
}

fn has_m2_key(value: &Value) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| M2_KEYS.contains(&k.as_str()) || has_m2_key(v)),
        Value::Array(items) => items.iter().any(has_m2_key),
        _ => false,
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AgentRelay {
    pub fn new(timeout: Duration) -> Self {
        AgentRelay {
            agents: Mutex::new(Vec::new()),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            timeout,
            planes: None,
        }
    }

    /// Relay a tenant's requests only through its workspace's agents.
    pub fn with_planes(mut self, planes: Arc<dyn DataPlaneStore>) -> Self {
        self.planes = Some(planes);
        self
    }

    /// The identities that may carry `tenant`'s requests (None: any).
    async fn allowed(&self, tenant: Tenant) -> AppResult<Option<Vec<String>>> {
        match &self.planes {
            None => Ok(None),
            Some(p) => Ok(Some(
                p.agents_for_workspace(tenant.account_id, tenant.workspace_id)
                    .await?,
            )),
        }
    }

    /// A session whose agent offered the relay; returns its slot.
    pub(super) fn register(&self, agent: &str, out: Outbound) -> u64 {
        let slot = self.next.fetch_add(1, Ordering::Relaxed);
        lock(&self.agents).push(Connected {
            slot,
            agent: agent.to_string(),
            out,
        });
        slot
    }

    pub(super) fn unregister(&self, slot: u64) {
        lock(&self.agents).retain(|c| c.slot != slot);
    }

    pub(super) fn on_written(&self, m: MetadataWritten) {
        self.resolve(&m.request_id, Reply::Written { error: m.error });
    }

    pub(super) fn on_read(&self, m: MetadataRead) {
        let reply = Reply::Read {
            content: m.content,
            error: m.error,
        };
        self.resolve(&m.request_id, reply);
    }

    fn resolve(&self, request_id: &str, reply: Reply) {
        if let Some(waiter) = lock(&self.pending).remove(request_id) {
            let _ = waiter.send(reply);
        }
    }

    /// Live outbound queues of the allowed agents, the most recently
    /// connected first.
    fn candidates(&self, allowed: Option<&[String]>) -> Vec<(String, Outbound)> {
        let mut agents = lock(&self.agents);
        agents.retain(|c| !c.out.is_closed());
        agents
            .iter()
            .rev()
            .filter(|c| allowed.is_none_or(|a| a.contains(&c.agent)))
            .map(|c| (c.agent.clone(), c.out.clone()))
            .collect()
    }

    /// Sends one request to the first allowed agent that takes it and
    /// awaits its reply.
    async fn request(&self, tenant: Tenant, request_id: String, body: Out) -> AppResult<Reply> {
        let allowed = self.allowed(tenant).await?;
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(request_id.clone(), tx);
        let message = ControlMessage { body: Some(body) };
        let mut sent_to = None;
        for (agent, out) in self.candidates(allowed.as_deref()) {
            if out.send(Ok(message.clone())).await.is_ok() {
                sent_to = Some(agent);
                break;
            }
        }
        let Some(agent) = sent_to else {
            lock(&self.pending).remove(&request_id);
            return Err(AppError::internal(
                "no agent of this workspace's data plane is connected to relay Iceberg metadata",
            ));
        };
        let reply = tokio::time::timeout(self.timeout, rx).await;
        lock(&self.pending).remove(&request_id);
        match reply {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => Err(AppError::internal(format!(
                "agent {agent} dropped a metadata relay request"
            ))),
            Err(_) => Err(AppError::internal(format!(
                "agent {agent} did not answer a metadata relay request in {:?}",
                self.timeout
            ))),
        }
    }
}

fn new_request_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[async_trait]
impl MetadataStore for AgentRelay {
    async fn write(&self, tenant: Tenant, location: &str, body: Vec<u8>) -> AppResult<()> {
        if !is_m1_metadata(&body) {
            return Err(AppError::internal(format!(
                "refusing to relay {location}: not Iceberg table metadata (M1)"
            )));
        }
        let request_id = new_request_id();
        let body = Out::WriteMetadata(WriteMetadata {
            request_id: request_id.clone(),
            location: location.to_string(),
            content: body,
        });
        match self.request(tenant, request_id, body).await? {
            Reply::Written { error } if error.is_empty() => Ok(()),
            Reply::Written { error } => Err(AppError::internal(format!(
                "agent could not write {location}: {error}"
            ))),
            Reply::Read { .. } => Err(AppError::internal("agent answered a write with a read")),
        }
    }

    async fn read(&self, tenant: Tenant, location: &str) -> AppResult<Vec<u8>> {
        let request_id = new_request_id();
        let body = Out::ReadMetadata(ReadMetadata {
            request_id: request_id.clone(),
            location: location.to_string(),
        });
        match self.request(tenant, request_id, body).await? {
            Reply::Read { content, error } if error.is_empty() => Ok(content),
            Reply::Read { error, .. } => Err(AppError::internal(format!(
                "agent could not read {location}: {error}"
            ))),
            Reply::Written { .. } => Err(AppError::internal("agent answered a read with a write")),
        }
    }
}

#[cfg(test)]
mod tests;
