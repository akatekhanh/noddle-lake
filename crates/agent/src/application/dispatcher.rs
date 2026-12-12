//! Slot accounting for one agent: which offers to claim, which jobs to start,
//! what to report. Pure and synchronous; the stream adapter drives it.
//!
//! A job whose lease the control plane no longer holds for this agent (a
//! heartbeat's LeaseRenewed leaves it out: the lease expired while the
//! stream was down, or the job was cancelled or given to another agent) is
//! *lost*: it is stopped and its result is never reported, so one attempt
//! never completes twice and two agents never both finish it. The same
//! happens to every running job when the control plane refuses this agent.

use super::protocol::{Inbound, Outbound};
use crate::domain::job::{ClaimedJob, JobKind, JobOutcome};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

/// Heartbeats remembered while their LeaseRenewed is outstanding.
const MAX_UNANSWERED_HEARTBEATS: usize = 8;

/// What the runtime must do after an inbound message.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Send(Outbound),
    /// Start running a job this agent won.
    Start(Box<ClaimedJob>),
    /// Stop a running job (CancelJob).
    Cancel(String),
    /// Stop a running job whose lease this agent no longer holds; its
    /// result is never reported.
    LeaseLost(String),
    /// The session is set up; heartbeat at this interval.
    Welcomed {
        heartbeat: Duration,
    },
}

#[derive(Clone, Debug)]
pub struct Dispatcher {
    slots: u32,
    version: String,
    /// Kinds announced in Hello and claimed from offers.
    kinds: Vec<JobKind>,
    running: BTreeSet<String>,
    /// The claim's attempt of each running job, sent with its reports.
    attempts: BTreeMap<String, u32>,
    claiming: BTreeSet<String>,
    /// Running jobs that are being stopped without a report.
    lost: BTreeSet<String>,
    /// The job lists of heartbeats not yet answered, oldest first.
    unanswered: VecDeque<BTreeSet<String>>,
}

impl Dispatcher {
    pub fn new(slots: u32, version: &str) -> Self {
        Self {
            slots,
            version: version.to_string(),
            kinds: JobKind::all().to_vec(),
            running: BTreeSet::new(),
            attempts: BTreeMap::new(),
            claiming: BTreeSet::new(),
            lost: BTreeSet::new(),
            unanswered: VecDeque::new(),
        }
    }

    /// Announce and claim only these kinds (e.g. no OLTP kinds without a server).
    pub fn with_kinds(mut self, kinds: Vec<JobKind>) -> Self {
        self.kinds = kinds;
        self
    }

    /// Slots not taken by running jobs or outstanding claims.
    pub fn free_slots(&self) -> u32 {
        let used = self.running.len() + self.claiming.len();
        self.slots
            .saturating_sub(u32::try_from(used).unwrap_or(u32::MAX))
    }

    /// The first message of every session. Claims in flight on a dead stream
    /// are forgotten: their results would never arrive.
    pub fn hello(&mut self) -> Outbound {
        self.claiming.clear();
        self.unanswered.clear();
        Outbound::Hello {
            agent_version: self.version.clone(),
            capabilities: self.kinds.clone(),
            free_slots: self.free_slots(),
        }
    }

    /// Lists every running job that is not lost, which renews their leases.
    pub fn heartbeat(&mut self) -> Outbound {
        let held: BTreeSet<String> = self.running.difference(&self.lost).cloned().collect();
        if self.unanswered.len() == MAX_UNANSWERED_HEARTBEATS {
            self.unanswered.pop_front();
        }
        self.unanswered.push_back(held.clone());
        Outbound::Heartbeat {
            running_job_ids: held.into_iter().collect(),
            free_slots: self.free_slots(),
        }
    }

    /// The control plane refused this agent: every running job is lost.
    /// Returns the jobs to stop.
    pub fn abandon_all(&mut self) -> Vec<String> {
        self.claiming.clear();
        self.unanswered.clear();
        let newly: Vec<String> = self.running.difference(&self.lost).cloned().collect();
        self.lost.extend(newly.iter().cloned());
        newly
    }

    pub fn on_message(&mut self, message: Inbound) -> Vec<Action> {
        match message {
            Inbound::Welcome {
                heartbeat_seconds, ..
            } => vec![Action::Welcomed {
                heartbeat: Duration::from_secs(u64::from(heartbeat_seconds.max(1))),
            }],
            Inbound::Offer { job_id, kind } => self.on_offer(job_id, &kind),
            Inbound::ClaimResult {
                job_id,
                granted,
                job,
            } => self.on_claim_result(&job_id, granted, job),
            Inbound::Cancel { job_id } if self.running.contains(&job_id) => {
                vec![Action::Cancel(job_id)]
            }
            Inbound::LeaseRenewed { job_ids } => self.on_lease_renewed(&job_ids),
            Inbound::Cancel { .. } => vec![],
        }
    }

    /// Answers the oldest unanswered heartbeat. Matching an older heartbeat
    /// than the one answered is still sound: a job running now that was in
    /// the older list was in every later list too.
    fn on_lease_renewed(&mut self, renewed: &[String]) -> Vec<Action> {
        let Some(sent) = self.unanswered.pop_front() else {
            return vec![];
        };
        let renewed: BTreeSet<&String> = renewed.iter().collect();
        let gone: Vec<String> = sent
            .into_iter()
            .filter(|id| !renewed.contains(id))
            .filter(|id| self.running.contains(id) && !self.lost.contains(id))
            .collect();
        self.lost.extend(gone.iter().cloned());
        gone.into_iter().map(Action::LeaseLost).collect()
    }

    fn on_offer(&mut self, job_id: String, kind: &str) -> Vec<Action> {
        let known = self.running.contains(&job_id) || self.claiming.contains(&job_id);
        let runnable = JobKind::parse(kind).is_some_and(|k| self.kinds.contains(&k));
        if known || !runnable || self.free_slots() == 0 {
            return vec![];
        }
        self.claiming.insert(job_id.clone());
        vec![Action::Send(Outbound::Claim { job_id })]
    }

    fn on_claim_result(
        &mut self,
        job_id: &str,
        granted: bool,
        job: Option<Box<ClaimedJob>>,
    ) -> Vec<Action> {
        self.claiming.remove(job_id);
        let Some(job) = job.filter(|_| granted) else {
            return vec![];
        };
        self.running.insert(job.job_id.clone());
        self.attempts.insert(job.job_id.clone(), job.attempt);
        vec![Action::Start(job)]
    }

    /// Whether progress of this job is still worth sending: it runs here
    /// and its lease is not lost.
    pub fn reports(&self, job_id: &str) -> bool {
        self.running.contains(job_id) && !self.lost.contains(job_id)
    }

    /// A job ended; returns what to report (nothing for a cancelled or lost job).
    pub fn on_finished(&mut self, job_id: &str, outcome: JobOutcome) -> Option<Outbound> {
        self.running.remove(job_id);
        let attempt = self.attempts.remove(job_id).unwrap_or(0);
        if self.lost.remove(job_id) {
            return None;
        }
        let job_id = job_id.to_string();
        match outcome {
            JobOutcome::Succeeded { summary } => Some(Outbound::Complete {
                job_id,
                attempt,
                result_json: summary.to_string(),
            }),
            JobOutcome::Failed { error, retryable } => Some(Outbound::Fail {
                job_id,
                attempt,
                error,
                retryable,
            }),
            JobOutcome::Cancelled => None,
        }
    }
}
