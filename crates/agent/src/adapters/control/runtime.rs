//! Drives the agent: dial out, say Hello, answer offers, run jobs, heartbeat,
//! and redial with backoff when the stream ends. Jobs outlive a broken
//! stream; their results wait in a backlog for the next session.

use super::convert;
use super::proto::agent_control_client::AgentControlClient;
use super::proto::{AgentMessage, ControlMessage};
use super::relay;
use super::tls::{TlsMaterial, connect};
use crate::application::dispatcher::{Action, Dispatcher};
use crate::application::executor::JobExecutor;
use crate::application::protocol::Outbound;
use crate::domain::backoff::Backoff;
use crate::domain::job::{ClaimedJob, JobOutcome};
use crate::ports::{MetadataFiles, ProgressSink};
use anyhow::{Context, Result};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::Interval;
use tokio_stream::wrappers::ReceiverStream;

type Finished = (String, JobOutcome);

pub struct AgentRuntime {
    url: String,
    tls: TlsMaterial,
    executor: Arc<JobExecutor>,
    dispatcher: Dispatcher,
    cancels: HashMap<String, watch::Sender<bool>>,
    finished_tx: mpsc::UnboundedSender<Finished>,
    finished_rx: mpsc::UnboundedReceiver<Finished>,
    progress_tx: mpsc::UnboundedSender<Outbound>,
    progress_rx: mpsc::UnboundedReceiver<Outbound>,
    /// Results not yet delivered to the control plane.
    backlog: VecDeque<Outbound>,
    /// Hybrid: the storage the metastore relays metadata files to.
    metadata: Option<Arc<dyn MetadataFiles>>,
}

/// One thing that happened during a session.
enum Event {
    // Boxed: a ControlMessage (claim results carry a JobSpec) is large.
    Control(Option<Box<ControlMessage>>),
    StreamError(tonic::Status),
    Heartbeat,
    Finished(Finished),
    Progress(Outbound),
}

/// JobProgress through the runtime's channel.
struct ChannelProgress(mpsc::UnboundedSender<Outbound>);

impl ProgressSink for ChannelProgress {
    fn report(&self, job_id: &str, message: &str, fraction: f64) {
        let _ = self.0.send(Outbound::Progress {
            job_id: job_id.to_string(),
            message: message.to_string(),
            fraction,
        });
    }
}

/// The state of one live stream.
struct Session {
    tx: mpsc::Sender<AgentMessage>,
    heartbeat: Option<Interval>,
}

impl AgentRuntime {
    pub fn new(
        url: String,
        tls: TlsMaterial,
        executor: Arc<JobExecutor>,
        dispatcher: Dispatcher,
    ) -> Self {
        let (finished_tx, finished_rx) = mpsc::unbounded_channel();
        let (progress_tx, progress_rx) = mpsc::unbounded_channel();
        Self {
            url,
            tls,
            executor,
            dispatcher,
            cancels: HashMap::new(),
            finished_tx,
            finished_rx,
            progress_tx,
            progress_rx,
            backlog: VecDeque::new(),
            metadata: None,
        }
    }

    /// Hybrid: serve the metastore's metadata relay with these files.
    pub fn with_metadata_relay(mut self, files: Arc<dyn MetadataFiles>) -> Self {
        self.metadata = Some(files);
        self
    }

    /// Runs until the process is stopped.
    pub async fn run(mut self) {
        let mut backoff = Backoff::new(Duration::from_millis(500), Duration::from_secs(30));
        loop {
            let ended = self.session(&mut backoff).await;
            log_session_end(&ended);
            tokio::time::sleep(backoff.next_delay()).await;
        }
    }

    async fn session(&mut self, backoff: &mut Backoff) -> Result<()> {
        let channel = connect(&self.url, &self.tls).await?;
        let (tx, rx) = mpsc::channel::<AgentMessage>(256);
        let mut hello = convert::outbound(self.dispatcher.hello());
        if self.metadata.is_some() {
            relay::offer(&mut hello);
        }
        tx.send(hello).await?;
        let mut inbound = AgentControlClient::new(channel)
            .connect(ReceiverStream::new(rx))
            .await
            .context("open the Connect stream")?
            .into_inner();
        let mut session = Session {
            tx,
            heartbeat: None,
        };
        loop {
            let event = tokio::select! {
                message = inbound.message() => match message {
                    Ok(m) => Event::Control(m.map(Box::new)),
                    Err(status) => Event::StreamError(status),
                },
                () = tick(&mut session.heartbeat) => Event::Heartbeat,
                Some(done) = self.finished_rx.recv() => Event::Finished(done),
                Some(p) = self.progress_rx.recv() => Event::Progress(p),
            };
            if !self.handle(event, &mut session, backoff).await? {
                return Ok(());
            }
        }
    }

    /// Returns false when the control plane closed the stream.
    async fn handle(
        &mut self,
        event: Event,
        session: &mut Session,
        backoff: &mut Backoff,
    ) -> Result<bool> {
        match event {
            Event::Control(None) => return Ok(false),
            Event::StreamError(status) => anyhow::bail!("stream error: {status}"),
            Event::Control(Some(message)) => self.on_control(*message, session, backoff).await?,
            Event::Heartbeat => send(&session.tx, self.dispatcher.heartbeat()).await?,
            Event::Progress(p) => send(&session.tx, p).await?,
            Event::Finished((job_id, outcome)) => {
                self.cancels.remove(&job_id);
                if let Some(result) = self.dispatcher.on_finished(&job_id, outcome) {
                    self.backlog.push_back(result);
                }
                self.flush_backlog(&session.tx).await?;
            }
        }
        Ok(true)
    }

    async fn on_control(
        &mut self,
        message: ControlMessage,
        session: &mut Session,
        backoff: &mut Backoff,
    ) -> Result<()> {
        let message = match relay::route(message) {
            relay::Routed::Relay(request) => {
                relay::spawn(self.metadata.clone(), request, session.tx.clone());
                return Ok(());
            }
            relay::Routed::Control(message) => *message,
        };
        let Some(inbound) = convert::inbound(message) else {
            return Ok(());
        };
        for action in self.dispatcher.on_message(inbound) {
            match action {
                Action::Send(out) => send(&session.tx, out).await?,
                Action::Start(job) => self.start(job),
                Action::Cancel(job_id) => self.cancel(&job_id),
                Action::Welcomed { heartbeat } => {
                    backoff.reset();
                    session.heartbeat = Some(tokio::time::interval(heartbeat));
                    self.flush_backlog(&session.tx).await?;
                }
            }
        }
        Ok(())
    }

    fn start(&mut self, job: Box<ClaimedJob>) {
        tracing::info!(job_id = %job.job_id, attempt = job.attempt, kind = job.spec.kind.as_str(), "job claimed");
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.cancels.insert(job.job_id.clone(), cancel_tx);
        let executor = self.executor.clone();
        let finished = self.finished_tx.clone();
        let progress = ChannelProgress(self.progress_tx.clone());
        tokio::spawn(async move {
            let outcome = executor.execute(&job, cancel_rx, &progress).await;
            tracing::info!(job_id = %job.job_id, outcome = outcome_name(&outcome), "job ended");
            let _ = finished.send((job.job_id, outcome));
        });
    }

    fn cancel(&mut self, job_id: &str) {
        if let Some(cancel) = self.cancels.get(job_id) {
            tracing::info!(job_id, "job cancelled by the control plane");
            let _ = cancel.send(true);
        }
    }

    /// Sends queued results in order; whatever fails stays queued.
    async fn flush_backlog(&mut self, tx: &mpsc::Sender<AgentMessage>) -> Result<()> {
        while let Some(message) = self.backlog.pop_front() {
            if tx.send(convert::outbound(message.clone())).await.is_err() {
                self.backlog.push_front(message);
                anyhow::bail!("stream closed while sending results");
            }
        }
        Ok(())
    }
}

fn log_session_end(ended: &Result<()>) {
    let reason = match ended {
        Ok(()) => "closed by the control plane".to_string(),
        Err(e) => format!("{e:#}"),
    };
    tracing::warn!("control stream ended ({reason}); redialing");
}

async fn send(tx: &mpsc::Sender<AgentMessage>, message: Outbound) -> Result<()> {
    tx.send(convert::outbound(message))
        .await
        .map_err(|_| anyhow::anyhow!("stream closed"))
}

async fn tick(heartbeat: &mut Option<Interval>) {
    match heartbeat {
        Some(interval) => {
            interval.tick().await;
        }
        None => std::future::pending::<()>().await,
    }
}

fn outcome_name(outcome: &JobOutcome) -> &'static str {
    match outcome {
        JobOutcome::Succeeded { .. } => "succeeded",
        JobOutcome::Failed { .. } => "failed",
        JobOutcome::Cancelled => "cancelled",
    }
}
