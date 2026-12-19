//! Drives the agent: dial out, say Hello, answer offers, run jobs, heartbeat,
//! and redial with backoff when the stream ends. Jobs outlive a broken
//! stream; their results wait in a backlog for the next session.
//!
//! When the control plane refuses this agent (R-11: not registered, revoked;
//! the stream ends with PERMISSION_DENIED or UNAUTHENTICATED) the agent stops
//! its running jobs without reporting them - their leases expire and other
//! agents of the data plane take them - and redials on the slow refusal
//! schedule with one clear log line per attempt. It never exits over it.

use super::convert;
use super::proto::agent_control_client::AgentControlClient;
use super::proto::{AgentMessage, ControlMessage};
use super::relay;
use super::tls::{TlsMaterial, connect};
use crate::application::dispatcher::{Action, Dispatcher};
use crate::application::executor::JobExecutor;
use crate::application::protocol::Outbound;
use crate::domain::ai::AiUsage;
use crate::domain::backoff::{Redial, STABLE_SESSION, SessionEnd};
use crate::domain::job::{ClaimedJob, JobOutcome};
use crate::ports::{MetadataFiles, ProgressSink};
use anyhow::Result;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::time::Interval;
use tokio_stream::wrappers::ReceiverStream;
use tonic::Code;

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
    /// When the current session was welcomed.
    welcomed_at: Option<Instant>,
}

/// Why a session stopped.
enum Stop {
    /// The control plane closed the stream.
    Closed,
    /// The control plane answered with an error status (at connect or later).
    Status(tonic::Status),
    /// Dial, TLS or local trouble.
    Other(anyhow::Error),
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

/// JobProgress of one claimed attempt through the runtime's channel.
struct ChannelProgress {
    tx: mpsc::UnboundedSender<Outbound>,
    attempt: u32,
}

impl ProgressSink for ChannelProgress {
    fn report(&self, job_id: &str, message: &str, fraction: f64) {
        let _ = self.tx.send(Outbound::Progress {
            job_id: job_id.to_string(),
            attempt: self.attempt,
            message: message.to_string(),
            fraction,
            ai: None,
        });
    }

    fn ai_usage(&self, job_id: &str, usage: AiUsage) {
        let _ = self.tx.send(Outbound::Progress {
            job_id: job_id.to_string(),
            attempt: self.attempt,
            message: "ai_functions".to_string(),
            fraction: -1.0,
            ai: Some(usage),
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
            welcomed_at: None,
        }
    }

    /// Hybrid: serve the metastore's metadata relay with these files.
    pub fn with_metadata_relay(mut self, files: Arc<dyn MetadataFiles>) -> Self {
        self.metadata = Some(files);
        self
    }

    /// Runs until the process is stopped.
    pub async fn run(mut self) {
        let mut redial = Redial::new();
        loop {
            self.welcomed_at = None;
            let stop = self.session().await.unwrap_or_else(Stop::Other);
            let stable = self
                .welcomed_at
                .is_some_and(|at| at.elapsed() >= STABLE_SESSION);
            let end = session_end(&stop, stable);
            let abandoned = match end {
                SessionEnd::Refused { .. } => self.abandon_all(),
                _ => 0,
            };
            let delay = redial.delay_after(end);
            log_session_end(&stop, end, abandoned, delay);
            tokio::time::sleep(delay).await;
        }
    }

    /// Refused: stop every running job; none of them is reported.
    fn abandon_all(&mut self) -> usize {
        let jobs = self.dispatcher.abandon_all();
        for job_id in &jobs {
            if let Some(cancel) = self.cancels.get(job_id) {
                let _ = cancel.send(true);
            }
        }
        jobs.len()
    }

    async fn session(&mut self) -> Result<Stop> {
        let channel = connect(&self.url, &self.tls).await?;
        let (tx, rx) = mpsc::channel::<AgentMessage>(256);
        let mut hello = convert::outbound(self.dispatcher.hello());
        if self.metadata.is_some() {
            relay::offer(&mut hello);
        }
        tx.send(hello).await?;
        let mut inbound = match AgentControlClient::new(channel)
            .connect(ReceiverStream::new(rx))
            .await
        {
            Ok(response) => response.into_inner(),
            Err(status) => return Ok(Stop::Status(status)),
        };
        let mut session = Session {
            tx,
            heartbeat: None,
        };
        loop {
            // Biased: a job's last progress (its final AI counts) was
            // sent before its result, so it goes out before the result.
            let event = tokio::select! {
                biased;
                message = inbound.message() => match message {
                    Ok(m) => Event::Control(m.map(Box::new)),
                    Err(status) => Event::StreamError(status),
                },
                () = tick(&mut session.heartbeat) => Event::Heartbeat,
                Some(p) = self.progress_rx.recv() => Event::Progress(p),
                Some(done) = self.finished_rx.recv() => Event::Finished(done),
            };
            if let Some(stop) = self.handle(event, &mut session).await? {
                return Ok(stop);
            }
        }
    }

    /// Returns why the session stops, if it does.
    async fn handle(&mut self, event: Event, session: &mut Session) -> Result<Option<Stop>> {
        match event {
            Event::Control(None) => return Ok(Some(Stop::Closed)),
            Event::StreamError(status) => return Ok(Some(Stop::Status(status))),
            Event::Control(Some(message)) => self.on_control(*message, session).await?,
            Event::Heartbeat => send(&session.tx, self.dispatcher.heartbeat()).await?,
            Event::Progress(p) => {
                // Nothing of a stopped (lost) job goes out.
                let live = match &p {
                    Outbound::Progress { job_id, .. } => self.dispatcher.reports(job_id),
                    _ => true,
                };
                if live {
                    send(&session.tx, p).await?;
                }
            }
            Event::Finished((job_id, outcome)) => {
                self.cancels.remove(&job_id);
                if let Some(result) = self.dispatcher.on_finished(&job_id, outcome) {
                    self.backlog.push_back(result);
                }
                self.flush_backlog(&session.tx).await?;
            }
        }
        Ok(None)
    }

    async fn on_control(&mut self, message: ControlMessage, session: &mut Session) -> Result<()> {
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
                Action::LeaseLost(job_id) => self.lease_lost(&job_id),
                Action::Welcomed { heartbeat } => {
                    self.welcomed_at = Some(Instant::now());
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
        let progress = ChannelProgress {
            tx: self.progress_tx.clone(),
            attempt: job.attempt,
        };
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

    fn lease_lost(&mut self, job_id: &str) {
        if let Some(cancel) = self.cancels.get(job_id) {
            tracing::warn!(
                job_id,
                "lease lost (the control plane no longer holds this job for this agent); stopping it without reporting a result"
            );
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

/// How the redial schedule sees a stop.
fn session_end(stop: &Stop, stable: bool) -> SessionEnd {
    match stop {
        Stop::Status(status) => match status.code() {
            Code::PermissionDenied | Code::Unauthenticated => SessionEnd::Refused { stable },
            Code::AlreadyExists => SessionEnd::Duplicate,
            _ => SessionEnd::Dropped { stable },
        },
        Stop::Closed | Stop::Other(_) => SessionEnd::Dropped { stable },
    }
}

fn stop_reason(stop: &Stop) -> String {
    match stop {
        Stop::Closed => "closed by the control plane".to_string(),
        Stop::Status(status) => format!("{:?}: {}", status.code(), status.message()),
        Stop::Other(e) => format!("{e:#}"),
    }
}

fn log_session_end(stop: &Stop, end: SessionEnd, abandoned: usize, delay: Duration) {
    let reason = stop_reason(stop);
    let retry_in = format!("{delay:?}");
    match end {
        SessionEnd::Refused { .. } => log_refused(&reason, abandoned, &retry_in),
        SessionEnd::Duplicate => log_duplicate(&reason, &retry_in),
        SessionEnd::Dropped { .. } => {
            tracing::warn!(%reason, %retry_in, "control stream ended; redialing");
        }
    }
}

fn log_refused(reason: &str, abandoned: usize, retry_in: &str) {
    tracing::error!(
        reason,
        abandoned_jobs = abandoned,
        retry_in,
        "the control plane refused this agent (certificate CN not registered for a data plane, or revoked); no claims, running jobs stopped without results; redialing"
    );
}

fn log_duplicate(reason: &str, retry_in: &str) {
    tracing::warn!(
        reason,
        retry_in,
        "another stream already holds this agent's identity (a second process with the same certificate, or our previous stream not yet timed out); redialing"
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_duplicates_and_drops_are_told_apart() {
        let status = |code| Stop::Status(tonic::Status::new(code, "x"));
        assert_eq!(
            session_end(&status(Code::PermissionDenied), false),
            SessionEnd::Refused { stable: false }
        );
        assert_eq!(
            session_end(&status(Code::Unauthenticated), true),
            SessionEnd::Refused { stable: true }
        );
        assert_eq!(
            session_end(&status(Code::AlreadyExists), true),
            SessionEnd::Duplicate
        );
        assert_eq!(
            session_end(&status(Code::Unavailable), false),
            SessionEnd::Dropped { stable: false }
        );
        assert_eq!(
            session_end(&Stop::Closed, true),
            SessionEnd::Dropped { stable: true }
        );
        assert_eq!(
            session_end(&Stop::Other(anyhow::anyhow!("dial")), false),
            SessionEnd::Dropped { stable: false }
        );
    }
}
