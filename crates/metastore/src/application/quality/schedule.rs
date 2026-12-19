//! The scheduler's side (AC-AI17-24): fire monitors whose cron slot has
//! come - a refresh started by the owner, skipped while one is active - and
//! set their next slot; settle active refreshes from their jobs. Each item
//! is handled in its own tenant's transaction; one failing does not stop
//! the others.

use super::refresh::settle;
use super::{QualityService, monitored_table};
use crate::domain::quality::{RefreshTrigger, StoredMonitor};
use crate::ports::{MonitorItem, UnitOfWork};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Principal;

/// Monitors and refreshes one tick looks at.
const BATCH: usize = 100;

/// What one tick did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub fired: usize,
    pub settled: usize,
}

impl QualityService {
    /// One scheduler pass.
    pub async fn tick(&self) -> AppResult<TickReport> {
        Ok(TickReport {
            fired: self.fire_due().await?,
            settled: self.settle_active().await?,
        })
    }

    async fn fire_due(&self) -> AppResult<usize> {
        let due = self.core.deps.quality_schedule.due(self.core.now(), BATCH);
        let mut fired = 0;
        for item in due.await? {
            match self.fire(item).await {
                Ok(f) => fired += usize::from(f),
                Err(e) => tracing::warn!(table = %item.table_id, error = %e, "quality slot failed"),
            }
        }
        Ok(fired)
    }

    async fn settle_active(&self) -> AppResult<usize> {
        let active = self.core.deps.quality_schedule.active_refreshes(BATCH);
        let mut settled = 0;
        for item in active.await? {
            match self.settle_item(item).await {
                Ok(c) => settled += usize::from(c),
                Err(e) => {
                    tracing::warn!(refresh = ?item.refresh_id, error = %e, "quality settle failed")
                }
            }
        }
        Ok(settled)
    }

    /// Fire one due monitor: move its slot on, then start a refresh as its
    /// owner unless one is active. A refresh that cannot start (its table
    /// changed, a metric table dropped) still moves the slot on.
    async fn fire(&self, item: MonitorItem) -> AppResult<bool> {
        let now = self.core.now();
        let mut uow = self.core.begin(item.tenant).await?;
        let Some(mut m) = uow.quality_monitors().lock_monitor(item.table_id).await? else {
            return Ok(false);
        };
        if m.next_refresh_at.is_none_or(|at| at > now) {
            return Ok(false);
        }
        m.next_refresh_at = self.next_slot(m.definition.schedule.as_ref())?;
        uow.quality_monitors().update_monitor(&m).await?;
        let started = self.start_scheduled(uow.as_mut(), item, &m).await?;
        self.core.commit(uow, item.tenant).await?;
        Ok(started)
    }

    /// The slot's refresh, unless one is active or it cannot start.
    async fn start_scheduled(
        &self,
        uow: &mut dyn UnitOfWork,
        item: MonitorItem,
        m: &StoredMonitor,
    ) -> AppResult<bool> {
        let Some(t) = uow.tables().table_by_id(m.table_id).await? else {
            return Ok(false);
        };
        let full_name = t.full_name();
        let (c, _, t) = monitored_table(uow, &full_name).await?;
        if self.active(uow, t.id).await? {
            return Ok(false);
        }
        let owner = Principal::new(m.owner.clone(), item.tenant, false);
        let started = self
            .start(uow, &owner, (&c, &t), (m, RefreshTrigger::Schedule))
            .await;
        match started {
            Ok(_) => Ok(true),
            Err(e @ (AppError::FailedPrecondition(_) | AppError::InvalidParameter(_))) => {
                tracing::warn!(table = %full_name, error = %e, "scheduled quality refresh not started");
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    async fn settle_item(&self, item: MonitorItem) -> AppResult<bool> {
        let Some(id) = item.refresh_id else {
            return Ok(false);
        };
        let mut uow = self.core.begin(item.tenant).await?;
        let Some(mut r) = uow.quality_monitors().refresh(id).await? else {
            return Ok(false);
        };
        let changed = settle(uow.as_mut(), &mut r, self.core.now()).await?;
        if changed {
            self.core.commit(uow, item.tenant).await?;
        }
        Ok(changed)
    }
}
