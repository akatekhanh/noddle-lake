//! In-memory platform records (phase 11): enough for the services to run
//! in unit tests; the rollup's sources are empty.

use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::platform_ops::fleet::{AgentStatus, FeatureFlag, FleetSettings, Release};
use crate::domain::platform_ops::lifecycle::{Closure, ClosureState};
use crate::domain::platform_ops::notices::Notice;
use crate::domain::platform_ops::staff::StaffAction;
use crate::domain::platform_ops::support::SupportAccess;
use crate::domain::platform_ops::usage::{UsageFilter, UsageGroup, UsageRecord, UsageRow};
use crate::ports::platform_ops::{
    AiUsageHour, CatalogStorage, ComputeTimeline, FleetPlane, FleetRecords, MartRefresh,
    RunningObject, StaffActions, StaffRecords, StreamIngestRun, UsageLedger,
};
use lake_kernel::application::AppResult;

#[derive(Default)]
pub struct MemPlatform {
    records: Mutex<Vec<UsageRecord>>,
    actions: Mutex<Vec<StaffAction>>,
    support: Mutex<Vec<SupportAccess>>,
    closures: Mutex<Vec<Closure>>,
    notices: Mutex<Vec<Notice>>,
    releases: Mutex<Vec<Release>>,
    settings: Mutex<Vec<FleetSettings>>,
    flags: Mutex<Vec<FeatureFlag>>,
}

fn upsert<T: Clone>(items: &Mutex<Vec<T>>, item: &T, same: impl Fn(&T) -> bool) {
    let mut v = items.lock().unwrap();
    v.retain(|x| !same(x));
    v.push(item.clone());
}

#[async_trait]
impl UsageLedger for MemPlatform {
    async fn rolled_until(&self, _source: &str) -> AppResult<Option<DateTime<Utc>>> {
        Ok(None)
    }
    async fn compute_timelines(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> AppResult<Vec<ComputeTimeline>> {
        Ok(Vec::new())
    }
    async fn stream_ingest_runs(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> AppResult<Vec<StreamIngestRun>> {
        Ok(Vec::new())
    }
    async fn ai_usage(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> AppResult<Vec<AiUsageHour>> {
        Ok(Vec::new())
    }
    async fn database_instances(&self) -> AppResult<Vec<RunningObject>> {
        Ok(Vec::new())
    }
    async fn serving_endpoints(&self) -> AppResult<Vec<RunningObject>> {
        Ok(Vec::new())
    }
    async fn catalog_storage(&self) -> AppResult<Vec<CatalogStorage>> {
        Ok(Vec::new())
    }
    async fn mart_refreshes(
        &self,
        _from: DateTime<Utc>,
        _to: DateTime<Utc>,
    ) -> AppResult<Vec<MartRefresh>> {
        Ok(Vec::new())
    }
    async fn vector_search_endpoints(&self) -> AppResult<Vec<(RunningObject, i64)>> {
        Ok(Vec::new())
    }
    async fn commit(
        &self,
        _source: &str,
        records: &[UsageRecord],
        _until: DateTime<Utc>,
    ) -> AppResult<u64> {
        let mut v = self.records.lock().unwrap();
        let mut n = 0;
        for r in records {
            if !v.iter().any(|x| x.id == r.id) {
                v.push(r.clone());
                n += 1;
            }
        }
        Ok(n)
    }
    async fn summary(
        &self,
        _filter: &UsageFilter,
        _groups: &[UsageGroup],
    ) -> AppResult<Vec<UsageRow>> {
        Ok(Vec::new())
    }
}

#[async_trait]
impl StaffRecords for MemPlatform {
    async fn record_action(&self, action: &StaffAction) -> AppResult<()> {
        self.actions.lock().unwrap().push(action.clone());
        Ok(())
    }
    async fn actions(
        &self,
        account: Option<Uuid>,
        actor: Option<&str>,
        _before_seq: Option<i64>,
        limit: usize,
    ) -> AppResult<StaffActions> {
        let v = self.actions.lock().unwrap();
        Ok(v.iter()
            .enumerate()
            .rev()
            .filter(|(_, a)| account.is_none_or(|id| a.account_id == Some(id)))
            .filter(|(_, a)| actor.is_none_or(|n| a.actor == n))
            .take(limit)
            .map(|(i, a)| (i64::try_from(i).unwrap_or(0), a.clone()))
            .collect())
    }
    async fn insert_support(&self, access: &SupportAccess) -> AppResult<()> {
        self.support.lock().unwrap().push(access.clone());
        Ok(())
    }
    async fn save_support(&self, access: &SupportAccess) -> AppResult<()> {
        upsert(&self.support, access, |x| x.id == access.id);
        Ok(())
    }
    async fn support(&self, id: Uuid) -> AppResult<Option<SupportAccess>> {
        Ok(self
            .support
            .lock()
            .unwrap()
            .iter()
            .find(|a| a.id == id)
            .cloned())
    }
    async fn support_list(
        &self,
        account: Option<Uuid>,
        limit: usize,
    ) -> AppResult<Vec<SupportAccess>> {
        let v = self.support.lock().unwrap();
        Ok(v.iter()
            .rev()
            .filter(|a| account.is_none_or(|id| a.account_id == id))
            .take(limit)
            .cloned()
            .collect())
    }
    async fn closure(&self, account: Uuid) -> AppResult<Option<Closure>> {
        let v = self.closures.lock().unwrap();
        Ok(v.iter().find(|c| c.account_id == account).cloned())
    }
    async fn save_closure(&self, closure: &Closure) -> AppResult<()> {
        upsert(&self.closures, closure, |x| {
            x.account_id == closure.account_id
        });
        Ok(())
    }
    async fn open_closures(&self) -> AppResult<Vec<Closure>> {
        let v = self.closures.lock().unwrap();
        Ok(v.iter()
            .filter(|c| matches!(c.state, ClosureState::Requested | ClosureState::Confirmed))
            .cloned()
            .collect())
    }
    async fn insert_notice(&self, notice: &Notice) -> AppResult<()> {
        self.notices.lock().unwrap().push(notice.clone());
        Ok(())
    }
    async fn withdraw_notice(&self, id: Uuid, at: DateTime<Utc>) -> AppResult<bool> {
        let mut v = self.notices.lock().unwrap();
        match v
            .iter_mut()
            .find(|n| n.id == id && n.withdrawn_at.is_none())
        {
            Some(n) => {
                n.withdrawn_at = Some(at);
                Ok(true)
            }
            None => Ok(false),
        }
    }
    async fn notices(&self, all: bool, now: DateTime<Utc>) -> AppResult<Vec<Notice>> {
        let v = self.notices.lock().unwrap();
        Ok(v.iter()
            .rev()
            .filter(|n| all || n.state(now) == "active")
            .cloned()
            .collect())
    }
}

#[async_trait]
impl FleetRecords for MemPlatform {
    async fn planes(&self) -> AppResult<Vec<FleetPlane>> {
        Ok(Vec::new())
    }
    async fn agent_statuses(&self) -> AppResult<Vec<AgentStatus>> {
        Ok(Vec::new())
    }
    async fn save_agent_statuses(&self, _statuses: &[AgentStatus]) -> AppResult<()> {
        Ok(())
    }
    async fn releases(&self) -> AppResult<Vec<Release>> {
        Ok(self
            .releases
            .lock()
            .unwrap()
            .iter()
            .rev()
            .cloned()
            .collect())
    }
    async fn release(&self, id: Uuid) -> AppResult<Option<Release>> {
        Ok(self
            .releases
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.id == id)
            .cloned())
    }
    async fn insert_release(&self, release: &Release) -> AppResult<()> {
        self.releases.lock().unwrap().push(release.clone());
        Ok(())
    }
    async fn save_release(&self, release: &Release) -> AppResult<()> {
        upsert(&self.releases, release, |x| x.id == release.id);
        Ok(())
    }
    async fn fleet_settings(&self) -> AppResult<Vec<FleetSettings>> {
        Ok(self.settings.lock().unwrap().clone())
    }
    async fn save_fleet_settings(&self, settings: &FleetSettings) -> AppResult<()> {
        upsert(&self.settings, settings, |x| {
            x.account_id == settings.account_id
        });
        Ok(())
    }
    async fn flags(&self, account: Option<Uuid>) -> AppResult<Vec<FeatureFlag>> {
        let v = self.flags.lock().unwrap();
        Ok(v.iter()
            .filter(|f| account.is_none_or(|id| f.account_id == id))
            .cloned()
            .collect())
    }
    async fn save_flag(&self, flag: &FeatureFlag) -> AppResult<()> {
        upsert(&self.flags, flag, |x| {
            x.account_id == flag.account_id && x.flag == flag.flag
        });
        Ok(())
    }
}
