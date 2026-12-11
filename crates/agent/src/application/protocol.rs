//! The agent stream (contracts/agent.proto) as plain types, so the
//! application never sees generated gRPC code.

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
    Progress {
        job_id: String,
        message: String,
        fraction: f64,
    },
    Complete {
        job_id: String,
        result_json: String,
    },
    Fail {
        job_id: String,
        error: String,
        retryable: bool,
    },
}
