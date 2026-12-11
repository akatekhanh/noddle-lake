//! One agent's stream: Hello first, then claims, heartbeats and results in,
//! offers, claim results, lease renewals and cancellations out. Ending the
//! stream releases nothing: leases expire on their own (agent.proto).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tonic::{Status, Streaming};
use uuid::Uuid;

use super::agent_relay::{AgentRelay, RELAY_CAPABILITY};
use super::proto::agent_message::Body as In;
use super::proto::control_message::Body as Out;
use super::proto::{
    self, AgentMessage, CancelJob, ClaimJob, ClaimResult, CompleteJob, ControlMessage, FailJob,
    Heartbeat, Hello, JobOffer, LeaseRenewed, Welcome,
};
use super::registry::{AgentRegistry, Introduction};
use crate::application::AppResult;
use crate::application::scheduler::{Claim, JobSpec, SchedulerService, parse_ids};
use crate::domain::JobKind;

type Outbound = mpsc::Sender<Result<ControlMessage, Status>>;

pub(super) struct Session {
    agent: String,
    scheduler: SchedulerService,
    out: Outbound,
    tick: Duration,
    kinds: Vec<JobKind>,
    free_slots: usize,
    /// Jobs this stream was granted and has not finished.
    held: HashSet<Uuid>,
    /// Hybrid: the metadata relay, and this stream's slot in it once the
    /// agent offered the relay in Hello.
    relay: Option<Arc<AgentRelay>>,
    relay_slot: Option<u64>,
    /// Where this stream reports its health (getDataPlanes).
    registry: Option<Arc<AgentRegistry>>,
    registry_slot: Option<u64>,
}

fn message(body: Out) -> ControlMessage {
    ControlMessage { body: Some(body) }
}

fn to_proto(spec: JobSpec) -> proto::JobSpec {
    proto::JobSpec {
        kind: spec.kind.as_str().to_string(),
        run_as: spec.run_as,
        workspace_id: spec.workspace_id.to_string(),
        catalog: spec.catalog,
        sql: spec.sql,
        serve_copy: spec.serve_copy.map(|c| proto::ServeCopy {
            mart_id: c.mart_id,
            source_table: c.source_table,
            snapshot_id: c.snapshot_id,
            target_table: c.target_table,
        }),
        catalog_token: spec.catalog_token,
        sync_table: spec.sync_table.map(|t| proto::SyncTable {
            synced_table_id: t.synced_table_id,
            source_table: t.source_table,
            snapshot_id: t.snapshot_id,
            database: t.database,
            target_table: t.target_table,
            drop: t.drop,
        }),
        change_feed: spec.change_feed.map(|f| proto::ChangeFeed {
            change_feed_id: f.change_feed_id,
            database: f.database,
            source_table: f.source_table,
            target_table: f.target_table,
            slot_name: f.slot_name,
            drop: f.drop,
            backfill: f.backfill,
        }),
        oltp_provision: spec.oltp_provision.map(|p| proto::OltpProvision {
            database: p.database,
            drop: p.drop,
        }),
    }
}

/// Kinds an agent with these Hello capabilities can run (agent.proto names
/// engines, e.g. "duckdb", or job kinds). None listed means every agent kind.
fn kinds_for(capabilities: &[String]) -> Vec<JobKind> {
    if capabilities.is_empty() {
        return JobKind::AGENT_KINDS.to_vec();
    }
    let has = |names: &[&str]| capabilities.iter().any(|c| names.contains(&c.as_str()));
    let mut kinds = Vec::new();
    if has(&["duckdb", "sql"]) {
        kinds.push(JobKind::Sql);
    }
    if has(&["serve_copy"]) {
        kinds.push(JobKind::ServeCopy);
    }
    for kind in [
        JobKind::SyncTable,
        JobKind::ChangeFeed,
        JobKind::OltpProvision,
    ] {
        if has(&[kind.as_str()]) {
            kinds.push(kind);
        }
    }
    kinds
}

fn claim_result(job_id: String, claim: Claim) -> ClaimResult {
    ClaimResult {
        job_id,
        granted: claim.granted,
        attempt: u32::try_from(claim.attempt).unwrap_or(0),
        lease_expires_at_unix_ms: claim.lease_expires_at.map_or(0, |t| t.timestamp_millis()),
        spec: claim.spec.map(to_proto),
    }
}

impl Session {
    pub(super) fn new(
        agent: String,
        scheduler: SchedulerService,
        out: Outbound,
        tick: Duration,
    ) -> Self {
        Session {
            agent,
            scheduler,
            out,
            tick,
            kinds: vec![],
            free_slots: 0,
            held: HashSet::new(),
            relay: None,
            relay_slot: None,
            registry: None,
            registry_slot: None,
        }
    }

    /// Report this stream's health to the registry.
    pub(super) fn with_registry(mut self, registry: Arc<AgentRegistry>) -> Self {
        self.registry = Some(registry);
        self
    }

    /// Hybrid: lets this stream carry relayed metadata requests.
    pub(super) fn with_relay(mut self, relay: Option<Arc<AgentRelay>>) -> Self {
        self.relay = relay;
        self
    }

    pub(super) async fn run(mut self, mut inbound: Streaming<AgentMessage>) {
        if let Err(status) = self.handshake(&mut inbound).await {
            let _ = self.out.send(Err(status)).await;
            return;
        }
        let mut ticker = tokio::time::interval(self.tick);
        while self.step(&mut inbound, &mut ticker).await {}
        if let (Some(relay), Some(slot)) = (&self.relay, self.relay_slot) {
            relay.unregister(slot);
        }
        if let (Some(registry), Some(slot)) = (&self.registry, self.registry_slot) {
            registry.leave(slot);
        }
        tracing::info!(agent = %self.agent, held = self.held.len(), "agent stream ended");
    }

    /// Handle one inbound message or one tick; false once the stream is over.
    async fn step(
        &mut self,
        inbound: &mut Streaming<AgentMessage>,
        ticker: &mut tokio::time::Interval,
    ) -> bool {
        tokio::select! {
            next = inbound.message() => {
                let Ok(Some(msg)) = next else { return false };
                self.on_message(msg).await;
            }
            _ = ticker.tick() => self.on_tick().await,
        }
        !self.out.is_closed()
    }

    /// The first message must be Hello; the answer is Welcome.
    async fn handshake(&mut self, inbound: &mut Streaming<AgentMessage>) -> Result<(), Status> {
        let first = inbound.message().await?;
        let Some(AgentMessage {
            body: Some(In::Hello(hello)),
        }) = first
        else {
            return Err(Status::invalid_argument("the first message must be Hello"));
        };
        self.join_relay(&hello.capabilities);
        self.on_hello(hello);
        let w = self.scheduler.welcome(&self.agent);
        tracing::info!(agent = %self.agent, kinds = ?self.kinds, "agent connected");
        self.send(Out::Welcome(Welcome {
            agent_id: w.agent_id,
            heartbeat_seconds: w.heartbeat_secs,
            lease_seconds: w.lease_secs,
        }))
        .await;
        Ok(())
    }

    fn join_relay(&mut self, capabilities: &[String]) {
        let offers = capabilities.iter().any(|c| c == RELAY_CAPABILITY);
        let Some(relay) = self.relay.as_ref().filter(|_| offers) else {
            return;
        };
        self.relay_slot = Some(relay.register(&self.agent, self.out.clone()));
        tracing::info!(agent = %self.agent, "agent serves the metadata relay");
    }

    fn on_hello(&mut self, hello: Hello) {
        self.kinds = kinds_for(&hello.capabilities);
        self.free_slots = usize::try_from(hello.free_slots).unwrap_or(0);
        let Some(registry) = &self.registry else {
            return;
        };
        let intro = Introduction {
            agent_id: &self.agent,
            version: &hello.agent_version,
            capabilities: &hello.capabilities,
            free_slots: hello.free_slots,
        };
        match self.registry_slot {
            Some(slot) => registry.reintroduce(slot, &intro),
            None => self.registry_slot = Some(registry.join(&intro)),
        }
    }

    /// Publish free slots and held jobs; `heartbeat` stamps the heartbeat time.
    fn report(&self, heartbeat: bool) {
        if let (Some(registry), Some(slot)) = (&self.registry, self.registry_slot) {
            let free = u32::try_from(self.free_slots).unwrap_or(u32::MAX);
            let running = u32::try_from(self.held.len()).unwrap_or(u32::MAX);
            registry.report(slot, free, running, heartbeat);
        }
    }

    async fn send(&self, body: Out) {
        // A closed channel means the stream is gone; the loop notices.
        let _ = self.out.send(Ok(message(body))).await;
    }

    fn log(&self, what: &str, result: AppResult<()>) {
        if let Err(e) = result {
            tracing::warn!(agent = %self.agent, error = %e, "{what} failed");
        }
    }

    async fn on_message(&mut self, msg: AgentMessage) {
        let heartbeat = matches!(msg.body, Some(In::Heartbeat(_)));
        let result = self.dispatch(msg.body).await;
        self.log("agent message", result);
        self.report(heartbeat);
    }

    async fn dispatch(&mut self, body: Option<In>) -> AppResult<()> {
        match body {
            Some(In::Heartbeat(h)) => self.on_heartbeat(h).await,
            Some(In::Claim(c)) => self.on_claim(c).await,
            Some(In::Complete(c)) => self.on_complete(c).await,
            Some(In::Fail(f)) => self.on_fail(f).await,
            Some(In::Progress(p)) => {
                tracing::debug!(agent = %self.agent, job = %p.job_id, fraction = p.fraction, "progress");
                Ok(())
            }
            Some(In::Hello(h)) => {
                self.on_hello(h);
                Ok(())
            }
            Some(In::MetadataWritten(m)) => {
                if let Some(relay) = &self.relay {
                    relay.on_written(m);
                }
                Ok(())
            }
            Some(In::MetadataRead(m)) => {
                if let Some(relay) = &self.relay {
                    relay.on_read(m);
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    async fn on_heartbeat(&mut self, h: Heartbeat) -> AppResult<()> {
        self.free_slots = usize::try_from(h.free_slots).unwrap_or(0);
        let running = parse_ids(&h.running_job_ids);
        let (renewed, until) = self.scheduler.heartbeat(&self.agent, &running).await?;
        self.send(Out::LeaseRenewed(LeaseRenewed {
            job_ids: renewed.iter().map(Uuid::to_string).collect(),
            lease_expires_at_unix_ms: until.timestamp_millis(),
        }))
        .await;
        Ok(())
    }

    async fn on_claim(&mut self, c: ClaimJob) -> AppResult<()> {
        let claim = self.scheduler.claim(&self.agent, &c.job_id).await?;
        if claim.granted
            && let Ok(id) = Uuid::parse_str(&c.job_id)
        {
            self.held.insert(id);
            self.free_slots = self.free_slots.saturating_sub(1);
        }
        self.send(Out::ClaimResult(claim_result(c.job_id, claim)))
            .await;
        Ok(())
    }

    fn release(&mut self, job_id: &str) {
        if let Ok(id) = Uuid::parse_str(job_id) {
            self.held.remove(&id);
        }
    }

    async fn on_complete(&mut self, c: CompleteJob) -> AppResult<()> {
        self.release(&c.job_id);
        let done = self
            .scheduler
            .complete(&self.agent, &c.job_id, &c.result_json)
            .await?;
        if !done {
            tracing::info!(agent = %self.agent, job = %c.job_id, "stale completion ignored");
        }
        Ok(())
    }

    async fn on_fail(&mut self, f: FailJob) -> AppResult<()> {
        self.release(&f.job_id);
        let done = self
            .scheduler
            .fail(&self.agent, &f.job_id, &f.error, f.retryable)
            .await?;
        if !done {
            tracing::info!(agent = %self.agent, job = %f.job_id, "stale failure ignored");
        }
        Ok(())
    }

    /// Push cancellations of held jobs, then offers for free slots.
    async fn on_tick(&mut self) {
        let result = self.push_cancellations().await;
        self.log("cancellation scan", result);
        let result = self.push_offers().await;
        self.log("offers", result);
    }

    async fn push_cancellations(&mut self) -> AppResult<()> {
        let held: Vec<Uuid> = self.held.iter().copied().collect();
        for id in self.scheduler.cancelled(&held).await? {
            self.held.remove(&id);
            self.send(Out::Cancel(CancelJob {
                job_id: id.to_string(),
            }))
            .await;
        }
        Ok(())
    }

    async fn push_offers(&mut self) -> AppResult<()> {
        for (id, kind) in self.scheduler.offers(&self.kinds, self.free_slots).await? {
            let offer = JobOffer {
                job_id: id.to_string(),
                kind: kind.as_str().to_string(),
            };
            self.send(Out::Offer(offer)).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_map_to_agent_kinds() {
        assert_eq!(kinds_for(&[]), JobKind::AGENT_KINDS.to_vec());
        assert_eq!(kinds_for(&["duckdb".into()]), vec![JobKind::Sql]);
        assert_eq!(kinds_for(&["serve_copy".into()]), vec![JobKind::ServeCopy]);
        assert!(kinds_for(&["spark".into()]).is_empty());
    }
}
