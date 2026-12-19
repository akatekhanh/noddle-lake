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
    AgentMessage, CancelJob, ClaimJob, CompleteJob, ControlMessage, FailJob, Heartbeat, Hello,
    JobOffer, JobProgress, LeaseRenewed, Welcome,
};
use super::registry::{AgentRegistry, Introduction};

#[path = "session_wire.rs"]
mod wire;

use crate::application::scheduler::{SchedulerService, parse_ids};
use crate::application::tenancy::data_planes::DataPlaneService;
use crate::domain::JobKind;
use lake_kernel::application::AppResult;
use wire::{claim_result, kinds_for};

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
    /// The agent's data plane (R-11): only its workspaces' jobs are offered
    /// and granted. Nil until admitted (then nothing matches).
    plane: Uuid,
    /// Re-checks the registration on every heartbeat (a revocation made by
    /// another process ends the stream then).
    planes: Option<DataPlaneService>,
    /// Why the stream ends early (revoked): sent as the stream's status.
    refused: Option<Status>,
}

fn message(body: Out) -> ControlMessage {
    ControlMessage { body: Some(body) }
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
            plane: Uuid::nil(),
            planes: None,
            refused: None,
        }
    }

    /// The admission the stream was opened with (R-11).
    pub(super) fn with_admission(mut self, plane: Uuid, planes: DataPlaneService) -> Self {
        self.plane = plane;
        self.planes = Some(planes);
        self
    }

    /// PERMISSION_DENIED once the agent's identity was revoked: by this
    /// process (the registry flags the slot) or, seen at a heartbeat, by
    /// any.
    async fn still_admitted(&mut self) -> bool {
        if self.refused.is_some() {
            return false;
        }
        let flagged = matches!((&self.registry, self.registry_slot), (Some(r), Some(slot)) if r.must_close(slot));
        let revoked = flagged
            || match &self.planes {
                Some(p) => !matches!(p.admit(&self.agent, false).await, Ok(Ok(_))),
                None => false,
            };
        if revoked {
            tracing::info!(agent = %self.agent, "agent identity revoked; closing its stream");
            self.refused = Some(Status::permission_denied(
                "this agent is not registered on any data plane (revoked)",
            ));
        }
        !revoked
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
                let heartbeat = matches!(msg.body, Some(In::Heartbeat(_)));
                if heartbeat && !self.still_admitted().await {
                    return self.end().await;
                }
                self.on_message(msg).await;
            }
            _ = ticker.tick() => {
                let flagged = matches!((&self.registry, self.registry_slot), (Some(r), Some(slot)) if r.must_close(slot));
                if flagged && !self.still_admitted().await {
                    return self.end().await;
                }
                self.on_tick().await;
            }
        }
        !self.out.is_closed()
    }

    /// End the stream with the refusal status; always false.
    async fn end(&mut self) -> bool {
        if let Some(status) = self.refused.take() {
            let _ = self.out.send(Err(status)).await;
        }
        false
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
            Some(In::Progress(p)) => self.on_progress(p).await,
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

    /// Progress only logs, except a sql job's AI counts (phase 14), kept
    /// for the job; a stale attempt's is noise.
    async fn on_progress(&self, p: JobProgress) -> AppResult<()> {
        tracing::debug!(agent = %self.agent, job = %p.job_id, attempt = p.attempt, fraction = p.fraction, "progress");
        if let Some(ai) = p.ai {
            self.scheduler
                .ai_progress(&self.agent, &p.job_id, p.attempt, wire::ai_usage(ai))
                .await?;
        }
        Ok(())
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
        let claim = self
            .scheduler
            .claim(&self.agent, self.plane, &c.job_id)
            .await?;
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
            .complete(&self.agent, &c.job_id, c.attempt, &c.result_json)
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
            .fail(&self.agent, &f.job_id, f.attempt, (&f.error, f.retryable))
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
        let offers = self
            .scheduler
            .offers(self.plane, &self.kinds, self.free_slots)
            .await?;
        let ids: Vec<Uuid> = offers.iter().map(|(id, _)| *id).collect();
        let placements = self.scheduler.placements(&ids).await?;
        for (id, kind) in offers {
            // A job queued before phase 6 has no compute: empty fields.
            let placed = placements.iter().find(|p| p.job_id == id);
            let offer = JobOffer {
                job_id: id.to_string(),
                kind: kind.as_str().to_string(),
                compute_id: placed.map(|p| p.compute_id.to_string()).unwrap_or_default(),
                engine: placed
                    .map(|p| p.engine.as_str().to_string())
                    .unwrap_or_default(),
            };
            self.send(Out::Offer(offer)).await;
        }
        Ok(())
    }
}
