//! The workspace purge seam (ADR-039): a workspace's serving database and,
//! in hybrid, its managed storage can only be removed by an agent of its
//! data plane. agent.proto has no message for it yet (planned: JobSpec
//! `WorkspacePurge workspace_purge = 15`, kind `workspace_purge`; the agent
//! side is crates/agent/src/application/purge.rs), so this adapter answers
//! that no channel reaches it and the purge reports what is left. Once the
//! contract carries the message, an adapter queueing `workspace_purge` jobs
//! replaces this one; the purge itself does not change.

use async_trait::async_trait;

use crate::ports::purge::{DataPlanePurge, PlaneReach, WorkspacePurge};
use lake_kernel::application::AppResult;

/// Why the seam is closed, as the purge report shows it.
pub const NO_CHANNEL: &str = "no channel reaches the data plane yet: agent.proto WorkspacePurge (kind workspace_purge) is pending";

/// Every workspace purge is unavailable.
pub struct NoWorkspacePurgeLink;

#[async_trait]
impl DataPlanePurge for NoWorkspacePurgeLink {
    async fn purge_workspace(&self, _request: &WorkspacePurge) -> AppResult<PlaneReach> {
        Ok(PlaneReach::Unavailable(NO_CHANNEL.to_string()))
    }
}
