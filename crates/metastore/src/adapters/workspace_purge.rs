//! The workspace purge seam (ADR-039) of a process that cannot queue jobs.
//! A workspace's serving database and, in hybrid, its managed storage can
//! only be removed by an agent of its data plane, through a
//! `workspace_purge` job (agent.proto WorkspacePurge). The metastore
//! process queues those itself (application/platform/purge_planes.rs,
//! set by `PurgeService::of_core`); `lake-purge` has neither the job
//! services nor the agent registry, so it keeps this link: the purge
//! reports what is left, and `lake-clickhouse-reconcile --orphans` sweeps
//! the serving databases afterwards.

use async_trait::async_trait;

use crate::ports::purge::{DataPlanePurge, PlaneReach, WorkspacePurge};
use lake_kernel::application::AppResult;

/// Why the seam is closed, as the purge report shows it.
pub const NO_CHANNEL: &str = "this process cannot queue workspace_purge jobs (the metastore process does); \
     sweep serving databases with lake-clickhouse-reconcile --orphans";

/// Every workspace purge is unavailable.
pub struct NoWorkspacePurgeLink;

#[async_trait]
impl DataPlanePurge for NoWorkspacePurgeLink {
    async fn purge_workspace(&self, _request: &WorkspacePurge) -> AppResult<PlaneReach> {
        Ok(PlaneReach::Unavailable(NO_CHANNEL.to_string()))
    }
}
