//! Generated proto messages <-> the application's protocol types.

use super::proto::{self, agent_message::Body as Up, control_message::Body as Down};
use crate::application::protocol::{Inbound, Outbound};
use crate::domain::job::{
    CatalogToken, ChangeFeed, ClaimedJob, JobKind, JobSpec, OltpProvision, ServeCopy, SyncTable,
};

pub fn outbound(message: Outbound) -> proto::AgentMessage {
    let body = match message {
        Outbound::Hello {
            agent_version,
            capabilities,
            free_slots,
        } => Up::Hello(proto::Hello {
            agent_version,
            capabilities: capabilities
                .iter()
                .map(|k| k.as_str().to_string())
                .collect(),
            free_slots,
        }),
        Outbound::Heartbeat {
            running_job_ids,
            free_slots,
        } => Up::Heartbeat(proto::Heartbeat {
            running_job_ids,
            free_slots,
        }),
        Outbound::Claim { job_id } => Up::Claim(proto::ClaimJob { job_id }),
        Outbound::Progress {
            job_id,
            message,
            fraction,
        } => Up::Progress(proto::JobProgress {
            job_id,
            message,
            fraction,
        }),
        Outbound::Complete {
            job_id,
            result_json,
        } => Up::Complete(proto::CompleteJob {
            job_id,
            result_json,
        }),
        Outbound::Fail {
            job_id,
            error,
            retryable,
        } => Up::Fail(proto::FailJob {
            job_id,
            error,
            retryable,
        }),
    };
    proto::AgentMessage { body: Some(body) }
}

/// None for an empty message or a claim result carrying an unusable spec.
pub fn inbound(message: proto::ControlMessage) -> Option<Inbound> {
    let inbound = match message.body? {
        Down::Welcome(w) => Inbound::Welcome {
            agent_id: w.agent_id,
            heartbeat_seconds: w.heartbeat_seconds,
            lease_seconds: w.lease_seconds,
        },
        Down::Offer(o) => Inbound::Offer {
            job_id: o.job_id,
            kind: o.kind,
        },
        Down::ClaimResult(r) => claim_result(r),
        Down::Cancel(c) => Inbound::Cancel { job_id: c.job_id },
        Down::LeaseRenewed(l) => Inbound::LeaseRenewed { job_ids: l.job_ids },
        // The runtime hands relay requests to `relay` before they get here.
        Down::WriteMetadata(_) | Down::ReadMetadata(_) => return None,
    };
    Some(inbound)
}

fn claim_result(r: proto::ClaimResult) -> Inbound {
    let job = r.spec.filter(|_| r.granted).and_then(|spec| {
        Some(Box::new(ClaimedJob {
            job_id: r.job_id.clone(),
            attempt: r.attempt,
            spec: job_spec(spec)?,
        }))
    });
    Inbound::ClaimResult {
        job_id: r.job_id,
        // A granted claim whose spec this agent cannot run is treated as lost;
        // its lease expires and another agent may take it.
        granted: r.granted && job.is_some(),
        job,
    }
}

fn job_spec(spec: proto::JobSpec) -> Option<JobSpec> {
    Some(JobSpec {
        kind: JobKind::parse(&spec.kind)?,
        run_as: spec.run_as,
        workspace_id: spec.workspace_id,
        catalog: spec.catalog,
        sql: spec.sql,
        serve_copy: spec.serve_copy.map(|c| ServeCopy {
            mart_id: c.mart_id,
            source_table: c.source_table,
            snapshot_id: c.snapshot_id,
            target_table: c.target_table,
        }),
        catalog_token: CatalogToken::new(spec.catalog_token),
        sync_table: spec.sync_table.map(|s| SyncTable {
            synced_table_id: s.synced_table_id,
            source_table: s.source_table,
            snapshot_id: s.snapshot_id,
            database: s.database,
            target_table: s.target_table,
            drop: s.drop,
        }),
        change_feed: spec.change_feed.map(|c| ChangeFeed {
            change_feed_id: c.change_feed_id,
            database: c.database,
            source_table: c.source_table,
            target_table: c.target_table,
            slot_name: c.slot_name,
            drop: c.drop,
            backfill: c.backfill,
        }),
        oltp_provision: spec.oltp_provision.map(|p| OltpProvision {
            database: p.database,
            drop: p.drop,
        }),
    })
}
