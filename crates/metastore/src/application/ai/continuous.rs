//! Continuous indexes (business-spec ai.vector_search): a scheduler pass
//! queues a `vector_sync` for every continuous index whose source table
//! has a newer snapshot than the one it was built from, unless a sync is
//! already open. The job runs as the index's creator, like a manual sync;
//! a source that gained a row filter or column mask is not followed.

use uuid::Uuid;

use super::super::Core;
use super::super::jobs::{DEFAULT_MAX_ATTEMPTS, enqueue_as};
use super::AiService;
use super::vector::{snapshot_of, sync_payload};
use crate::domain::JobKind;
use crate::domain::ai::{IndexStatus, SyncMode, VectorIndex};
use crate::ports::UnitOfWork;
use lake_kernel::application::AppResult;
use lake_kernel::domain::{Principal, Tenant};

/// Most continuous indexes one pass looks at.
const FOLLOW_BATCH: usize = 500;

/// Queue a sync of `index` at `snapshot`, run as its creator, and mark the
/// index SYNCING (a PROVISIONING index stays so until its first build).
pub(super) async fn queue_sync(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    index: &mut VectorIndex,
    snapshot: i64,
) -> AppResult<()> {
    let catalog = index.name.split('.').next().unwrap_or_default().to_string();
    let payload = sync_payload(index, &catalog, snapshot);
    let creator = index.creator.clone();
    let new = (JobKind::VectorSync, payload, DEFAULT_MAX_ATTEMPTS);
    let job = enqueue_as(core, uow, p, Some(&creator), new).await?;
    index.last_job_id = Some(job.id);
    if index.status != IndexStatus::Provisioning {
        index.status = IndexStatus::Syncing;
    }
    uow.ai().update_index(index).await
}

/// The snapshot a continuous index should move to now, if any: the source's
/// current one when it differs from the last build, no sync is open, and
/// the last sync did not already fail at that very snapshot.
async fn due_snapshot(uow: &mut dyn UnitOfWork, index: &VectorIndex) -> AppResult<Option<i64>> {
    if index.sync != SyncMode::Continuous {
        return Ok(None);
    }
    let Some(source) = uow.tables().table_by_id(index.source_table_id).await? else {
        return Ok(None);
    };
    let Some(snapshot) = snapshot_of(&source) else {
        return Ok(None);
    };
    if index.last_synced_snapshot == Some(snapshot) {
        return Ok(None);
    }
    if let Some(job_id) = index.last_job_id
        && let Some(job) = uow.jobs().get(job_id).await?
    {
        let tried = job.payload.get("snapshot_id").and_then(|v| v.as_i64());
        if !job.status.is_terminal() || tried == Some(snapshot) {
            return Ok(None);
        }
    }
    if !uow.policies().table_policies(source.id).await?.is_empty() {
        tracing::warn!(index = %index.name, "continuous index not followed: its source has a row filter or column mask");
        return Ok(None);
    }
    Ok(Some(snapshot))
}

impl AiService {
    /// One scheduler pass over continuous indexes; returns how many syncs
    /// were queued. One index failing does not stop the others.
    pub async fn follow_sources(&self) -> AppResult<usize> {
        let due = self
            .core
            .deps
            .ai_fleet
            .continuous_indexes(FOLLOW_BATCH)
            .await?;
        let mut queued = 0;
        for (tenant, id) in due {
            match self.follow(tenant, id).await {
                Ok(q) => queued += usize::from(q),
                Err(e) => tracing::warn!(index = %id, error = %e, "continuous index sync failed"),
            }
        }
        Ok(queued)
    }

    async fn follow(&self, tenant: Tenant, id: Uuid) -> AppResult<bool> {
        let mut uow = self.core.begin(tenant).await?;
        let Some(mut index) = uow.ai().index_by_id(id).await? else {
            return Ok(false);
        };
        let Some(snapshot) = due_snapshot(uow.as_mut(), &index).await? else {
            return Ok(false);
        };
        let creator = Principal::new(index.creator.clone(), tenant, false);
        queue_sync(&self.core, uow.as_mut(), &creator, &mut index, snapshot).await?;
        self.core.commit(uow, tenant).await?;
        Ok(true)
    }
}
