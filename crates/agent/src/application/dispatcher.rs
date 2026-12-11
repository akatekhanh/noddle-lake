//! Slot accounting for one agent: which offers to claim, which jobs to start,
//! what to report. Pure and synchronous; the stream adapter drives it.

use super::protocol::{Inbound, Outbound};
use crate::domain::job::{ClaimedJob, JobKind, JobOutcome};
use std::collections::BTreeSet;
use std::time::Duration;

/// What the runtime must do after an inbound message.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Send(Outbound),
    /// Start running a job this agent won.
    Start(Box<ClaimedJob>),
    /// Stop a running job (CancelJob).
    Cancel(String),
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
    claiming: BTreeSet<String>,
}

impl Dispatcher {
    pub fn new(slots: u32, version: &str) -> Self {
        Self {
            slots,
            version: version.to_string(),
            kinds: JobKind::all().to_vec(),
            running: BTreeSet::new(),
            claiming: BTreeSet::new(),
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
        Outbound::Hello {
            agent_version: self.version.clone(),
            capabilities: self.kinds.clone(),
            free_slots: self.free_slots(),
        }
    }

    /// Lists every running job, which renews their leases.
    pub fn heartbeat(&self) -> Outbound {
        Outbound::Heartbeat {
            running_job_ids: self.running.iter().cloned().collect(),
            free_slots: self.free_slots(),
        }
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
            Inbound::Cancel { .. } | Inbound::LeaseRenewed { .. } => vec![],
        }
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
        vec![Action::Start(job)]
    }

    /// A job ended; returns what to report (nothing for a cancelled job).
    pub fn on_finished(&mut self, job_id: &str, outcome: JobOutcome) -> Option<Outbound> {
        self.running.remove(job_id);
        let job_id = job_id.to_string();
        match outcome {
            JobOutcome::Succeeded { summary } => Some(Outbound::Complete {
                job_id,
                result_json: summary.to_string(),
            }),
            JobOutcome::Failed { error, retryable } => Some(Outbound::Fail {
                job_id,
                error,
                retryable,
            }),
            JobOutcome::Cancelled => None,
        }
    }
}
