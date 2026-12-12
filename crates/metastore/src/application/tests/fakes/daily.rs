//! In-memory query history, database-instance daily use and the OLTP fleet.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Mem, MemUow};
use crate::domain::insights::{HistoryFilter, HistoryKey, QueryHistoryEntry};
use crate::domain::oltp_daily::{BackupKind, DatabaseBackup};
use crate::domain::{DatabaseInstance, InstanceState};
use crate::ports::{
    DueBackup, ExpiredBackup, OltpDailyRepository, OltpFleet, QueryHistoryRepository,
};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

/// Rows of migration 0012.
#[derive(Clone, Default)]
pub struct Daily {
    /// (account, entry)
    pub history: Vec<(Uuid, QueryHistoryEntry)>,
    /// (account, backup)
    pub backups: Vec<(Uuid, DatabaseBackup)>,
    /// (backup, its deletion job)
    pub deletions: Vec<(Uuid, Uuid)>,
}

fn matches(e: &QueryHistoryEntry, f: &HistoryFilter, after: Option<HistoryKey>) -> bool {
    f.compute_id.is_none_or(|c| e.compute_id == c)
        && f.principal.as_ref().is_none_or(|p| &e.principal == p)
        && f.status.as_ref().is_none_or(|s| &e.status == s)
        && f.start_time.is_none_or(|t| e.started_at >= t)
        && f.end_time.is_none_or(|t| e.started_at < t)
        && f.min_duration_ms
            .is_none_or(|d| e.duration_ms.is_some_and(|x| x >= d))
        && after.is_none_or(|k| (e.started_at, e.statement_id) < k)
}

#[async_trait]
impl QueryHistoryRepository for MemUow {
    async fn upsert(&mut self, entries: &[QueryHistoryEntry]) -> AppResult<()> {
        let acc = self.tenant.account_id;
        for e in entries {
            let rows = &mut self.work.daily.history;
            match rows
                .iter_mut()
                .find(|(_, x)| x.workspace_id == e.workspace_id && x.statement_id == e.statement_id)
            {
                Some((_, x)) if x.status == "running" => *x = e.clone(),
                Some(_) => {}
                None => rows.push((acc, e.clone())),
            }
        }
        Ok(())
    }

    async fn list(
        &mut self,
        f: &HistoryFilter,
        after: Option<HistoryKey>,
        limit: usize,
    ) -> AppResult<Vec<QueryHistoryEntry>> {
        let t = self.tenant;
        let mut rows: Vec<QueryHistoryEntry> = self
            .work
            .daily
            .history
            .iter()
            .filter(|(a, e)| *a == t.account_id && e.workspace_id == t.workspace_id)
            .map(|(_, e)| e.clone())
            .filter(|e| matches(e, f, after))
            .collect();
        rows.sort_by_key(|e| std::cmp::Reverse((e.started_at, e.statement_id)));
        rows.truncate(limit);
        Ok(rows)
    }
}

impl MemUow {
    fn with_job(&self, mut b: DatabaseBackup) -> DatabaseBackup {
        if let Some(j) = self.work.jobs.iter().find(|j| j.id == b.id) {
            b.job_status = j.status;
            b.size_bytes = j
                .result
                .as_ref()
                .and_then(|r| r.get("size_bytes"))
                .and_then(serde_json::Value::as_i64);
        }
        b
    }
}

#[async_trait]
impl OltpDailyRepository for MemUow {
    async fn save_instance(&mut self, i: &DatabaseInstance) -> AppResult<()> {
        if let Some(x) = self.work.instances.iter_mut().find(|x| x.id == i.id) {
            *x = i.clone();
        }
        Ok(())
    }

    async fn set_state(
        &mut self,
        id: Uuid,
        from: InstanceState,
        to: InstanceState,
    ) -> AppResult<bool> {
        let found = self
            .work
            .instances
            .iter_mut()
            .find(|x| x.id == id && x.state == from);
        Ok(found.map(|x| x.state = to).is_some())
    }

    async fn insert_backup(&mut self, b: &DatabaseBackup) -> AppResult<()> {
        let acc = self.tenant.account_id;
        self.work.daily.backups.push((acc, b.clone()));
        Ok(())
    }

    async fn list_backups(
        &mut self,
        instance: Uuid,
        now: DateTime<Utc>,
        limit: usize,
    ) -> AppResult<Vec<DatabaseBackup>> {
        let mut rows: Vec<DatabaseBackup> = self
            .work
            .daily
            .backups
            .iter()
            .filter(|(_, b)| b.instance_id == instance && b.expires_at.is_none_or(|e| e > now))
            .map(|(_, b)| self.with_job(b.clone()))
            .collect();
        rows.sort_by_key(|b| std::cmp::Reverse((b.created_at, b.id)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn backup_of_job(&mut self, job: Uuid) -> AppResult<Option<DatabaseBackup>> {
        let found = self
            .work
            .daily
            .backups
            .iter()
            .find(|(_, b)| b.id == job)
            .map(|(_, b)| b.clone());
        Ok(found.map(|b| self.with_job(b)))
    }

    async fn set_backup_deletion(&mut self, backup: Uuid, job: Uuid) -> AppResult<()> {
        let rows = &mut self.work.daily.deletions;
        rows.retain(|(b, _)| *b != backup);
        rows.push((backup, job));
        Ok(())
    }

    async fn forget_backup(&mut self, backup: Uuid) -> AppResult<()> {
        self.work.daily.backups.retain(|(_, b)| b.id != backup);
        self.work.daily.deletions.retain(|(b, _)| *b != backup);
        Ok(())
    }
}

/// The OLTP fleet over the same memory (every tenant).
pub struct MemOltpFleet(pub Arc<Mutex<Mem>>);

#[async_trait]
impl OltpFleet for MemOltpFleet {
    async fn due_backups(&self, before: DateTime<Utc>, limit: usize) -> AppResult<Vec<DueBackup>> {
        let mem = self.0.lock().unwrap();
        // Instances carry no account in memory: tests run in the dev account.
        let account_id = Tenant::dev().account_id;
        Ok(mem
            .instances
            .iter()
            .filter(|i| i.state == InstanceState::Available)
            .filter(|i| {
                !mem.daily.backups.iter().any(|(_, b)| {
                    b.instance_id == i.id
                        && b.kind == BackupKind::Scheduled
                        && b.created_at >= before
                })
            })
            .take(limit)
            .map(|i| DueBackup {
                tenant: Tenant {
                    account_id,
                    workspace_id: i.workspace_id,
                },
                instance_id: i.id,
            })
            .collect())
    }

    async fn expired_backups(
        &self,
        now: DateTime<Utc>,
        limit: usize,
    ) -> AppResult<Vec<ExpiredBackup>> {
        let mem = self.0.lock().unwrap();
        let status = |id: Uuid| mem.jobs.iter().find(|j| j.id == id).map(|j| j.status);
        Ok(mem
            .daily
            .backups
            .iter()
            .filter(|(_, b)| b.expires_at.is_some_and(|e| e < now))
            .filter_map(|(account_id, b)| {
                let deletion = mem.daily.deletions.iter().find(|(x, _)| *x == b.id);
                let deletion_status = deletion.and_then(|(_, j)| status(*j));
                Some(ExpiredBackup {
                    tenant: Tenant {
                        account_id: *account_id,
                        workspace_id: b.workspace_id,
                    },
                    backup_id: b.id,
                    instance_id: b.instance_id,
                    backup_status: status(b.id)?,
                    deletion_status,
                })
            })
            .take(limit)
            .collect())
    }
}
