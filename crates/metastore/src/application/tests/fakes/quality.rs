//! In-memory QualityMonitorRepository and QualitySchedule (migration 0044).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Mem, MemUow};
use crate::domain::quality::{MonitorRefresh, StoredMonitor};
use crate::ports::{MonitorItem, QualityMonitorRepository, QualitySchedule};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

/// Monitors (with their account) and refreshes.
#[derive(Clone, Default)]
pub struct Quality {
    pub monitors: Vec<(Uuid, StoredMonitor)>,
    pub refreshes: Vec<(Uuid, MonitorRefresh)>,
}

#[async_trait]
impl QualityMonitorRepository for MemUow {
    async fn monitor(&mut self, table: Uuid) -> AppResult<Option<StoredMonitor>> {
        let account = self.tenant.account_id;
        Ok(self
            .work
            .quality
            .monitors
            .iter()
            .find(|(a, m)| *a == account && m.table_id == table)
            .map(|(_, m)| m.clone()))
    }

    async fn lock_monitor(&mut self, table: Uuid) -> AppResult<Option<StoredMonitor>> {
        self.monitor(table).await
    }

    async fn insert_monitor(&mut self, m: &StoredMonitor) -> AppResult<()> {
        if self.monitor(m.table_id).await?.is_some() {
            return Err(AppError::AlreadyExists(
                "ALREADY_EXISTS: the table already has a quality monitor".into(),
            ));
        }
        let account = self.tenant.account_id;
        self.work.quality.monitors.push((account, m.clone()));
        Ok(())
    }

    async fn update_monitor(&mut self, m: &StoredMonitor) -> AppResult<()> {
        let account = self.tenant.account_id;
        if let Some((_, row)) = self
            .work
            .quality
            .monitors
            .iter_mut()
            .find(|(a, r)| *a == account && r.table_id == m.table_id)
        {
            *row = m.clone();
        }
        Ok(())
    }

    async fn delete_monitor(&mut self, table: Uuid) -> AppResult<()> {
        let account = self.tenant.account_id;
        let q = &mut self.work.quality;
        q.monitors
            .retain(|(a, m)| !(*a == account && m.table_id == table));
        q.refreshes
            .retain(|(a, r)| !(*a == account && r.table_id == table));
        Ok(())
    }

    async fn refreshes(&mut self, table: Uuid, limit: usize) -> AppResult<Vec<MonitorRefresh>> {
        let account = self.tenant.account_id;
        let mut out: Vec<MonitorRefresh> = self
            .work
            .quality
            .refreshes
            .iter()
            .filter(|(a, r)| *a == account && r.table_id == table)
            .map(|(_, r)| r.clone())
            .collect();
        out.sort_by_key(|r| std::cmp::Reverse((r.created_at, r.id)));
        out.truncate(limit);
        Ok(out)
    }

    async fn refresh(&mut self, id: Uuid) -> AppResult<Option<MonitorRefresh>> {
        let account = self.tenant.account_id;
        Ok(self
            .work
            .quality
            .refreshes
            .iter()
            .find(|(a, r)| *a == account && r.id == id)
            .map(|(_, r)| r.clone()))
    }

    async fn insert_refresh(&mut self, r: &MonitorRefresh) -> AppResult<()> {
        let account = self.tenant.account_id;
        let busy = self
            .work
            .quality
            .refreshes
            .iter()
            .any(|(a, x)| *a == account && x.table_id == r.table_id && x.state.is_active());
        if busy {
            return Err(AppError::FailedPrecondition(
                "FAILED_PRECONDITION: a refresh of this monitor is already pending or running"
                    .into(),
            ));
        }
        self.work.quality.refreshes.push((account, r.clone()));
        Ok(())
    }

    async fn save_refresh(&mut self, r: &MonitorRefresh) -> AppResult<()> {
        if let Some((_, row)) = self
            .work
            .quality
            .refreshes
            .iter_mut()
            .find(|(_, x)| x.id == r.id)
        {
            *row = r.clone();
        }
        Ok(())
    }
}

/// QualitySchedule over the shared store (every tenant).
pub struct MemQualitySchedule(pub Arc<Mutex<Mem>>);

#[async_trait]
impl QualitySchedule for MemQualitySchedule {
    async fn due(&self, now: DateTime<Utc>, limit: usize) -> AppResult<Vec<MonitorItem>> {
        let mem = self.0.lock().unwrap();
        Ok(mem
            .quality
            .monitors
            .iter()
            .filter(|(_, m)| m.next_refresh_at.is_some_and(|at| at <= now))
            .take(limit)
            .map(|(account, m)| MonitorItem {
                tenant: Tenant {
                    account_id: *account,
                    workspace_id: m.workspace_id,
                },
                table_id: m.table_id,
                refresh_id: None,
            })
            .collect())
    }

    async fn active_refreshes(&self, limit: usize) -> AppResult<Vec<MonitorItem>> {
        let mem = self.0.lock().unwrap();
        Ok(mem
            .quality
            .refreshes
            .iter()
            .filter(|(_, r)| r.state.is_active())
            .take(limit)
            .map(|(account, r)| MonitorItem {
                tenant: Tenant {
                    account_id: *account,
                    workspace_id: r.workspace_id,
                },
                table_id: r.table_id,
                refresh_id: Some(r.id),
            })
            .collect())
    }
}
