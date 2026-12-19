//! The agent stream (contracts/agent.proto) as plain types, so the
//! application never sees generated gRPC code.

use crate::domain::ai::AiUsage;
use crate::domain::job::{ClaimedJob, JobKind};

/// What the control plane sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Inbound {
    Welcome {
        agent_id: String,
        heartbeat_seconds: u32,
        lease_seconds: u32,
    },
    Offer {
        job_id: String,
        kind: String,
    },
    /// `job` is set only when granted.
    ClaimResult {
        job_id: String,
        granted: bool,
        job: Option<Box<ClaimedJob>>,
    },
    Cancel {
        job_id: String,
    },
    LeaseRenewed {
        job_ids: Vec<String>,
    },
}

/// What the agent sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Outbound {
    Hello {
        agent_version: String,
        capabilities: Vec<JobKind>,
        free_slots: u32,
    },
    Heartbeat {
        running_job_ids: Vec<String>,
        free_slots: u32,
    },
    Claim {
        job_id: String,
    },
    /// `attempt` is the claim's (ClaimResult.attempt), on every report, so
    /// the control plane can ignore one of an earlier attempt.
    Progress {
        job_id: String,
        attempt: u32,
        message: String,
        fraction: f64,
        /// A sql job's AI function counts so far (phase 14).
        ai: Option<AiUsage>,
    },
    Complete {
        job_id: String,
        attempt: u32,
        result_json: String,
    },
    Fail {
        job_id: String,
        attempt: u32,
        error: String,
        retryable: bool,
    },
}
