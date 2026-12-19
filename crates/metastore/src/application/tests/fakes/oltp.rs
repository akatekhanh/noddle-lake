//! In-memory OltpRepository.

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use super::repos::{dup, page};
use crate::domain::{ChangeFeed, DatabaseInstance, InstanceLevel, OltpCleanup, SyncedTable};
use crate::ports::OltpRepository;
use lake_kernel::application::AppResult;
use lake_kernel::ports::StoredSubject;

fn remove<T>(items: &mut Vec<T>, id: impl Fn(&T) -> bool) -> bool {
    let before = items.len();
    items.retain(|x| !id(x));
    items.len() != before
}

#[async_trait]
impl OltpRepository for MemUow {
    async fn insert_instance(&mut self, i: &DatabaseInstance) -> AppResult<()> {
        let w = &mut self.work.instances;
        if w.iter()
            .any(|x| x.workspace_id == i.workspace_id && x.name == i.name)
        {
            return Err(dup());
        }
        w.push(i.clone());
        Ok(())
    }
    async fn instance_by_name(&mut self, name: &str) -> AppResult<Option<DatabaseInstance>> {
        Ok(self.work.instances.iter().find(|x| x.name == name).cloned())
    }
    async fn instance(&mut self, id: Uuid) -> AppResult<Option<DatabaseInstance>> {
        Ok(self.work.instances.iter().find(|x| x.id == id).cloned())
    }
    async fn list_instances(
        &mut self,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<DatabaseInstance>> {
        let items = self.work.instances.iter().cloned();
        Ok(page(items, |i| i.name.clone(), after, limit))
    }
    async fn delete_instance(&mut self, id: Uuid) -> AppResult<bool> {
        Ok(remove(&mut self.work.instances, |x| x.id == id))
    }
    async fn dependents(&mut self, instance: Uuid) -> AppResult<i64> {
        let synced = self
            .work
            .synced
            .iter()
            .filter(|x| x.instance_id == instance)
            .count();
        let feeds = self
            .work
            .feeds
            .iter()
            .filter(|x| x.instance_id == instance)
            .count();
        Ok(i64::try_from(synced + feeds).unwrap_or(i64::MAX))
    }
    async fn instance_acl(&mut self, instance: Uuid) -> AppResult<Vec<(String, InstanceLevel)>> {
        let mut rows: Vec<_> = self
            .work
            .instance_acl
            .iter()
            .filter(|(i, _, _, _)| *i == instance)
            .map(|(_, p, l, _)| (p.clone(), *l))
            .collect();
        rows.sort();
        Ok(rows)
    }
    async fn instance_acl_add(
        &mut self,
        instance: Uuid,
        p: &str,
        l: InstanceLevel,
        subject: &str,
    ) -> AppResult<bool> {
        if self
            .work
            .instance_acl
            .iter()
            .any(|(i, x, y, _)| *i == instance && x == p && *y == l)
        {
            return Ok(false);
        }
        self.work
            .instance_acl
            .push((instance, p.to_string(), l, subject.to_string()));
        Ok(true)
    }
    async fn instance_acl_remove(
        &mut self,
        instance: Uuid,
        p: &str,
        l: InstanceLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let at = self
            .work
            .instance_acl
            .iter()
            .position(|(i, x, y, _)| *i == instance && x == p && *y == l);
        Ok(at.map(|at| StoredSubject(Some(self.work.instance_acl.remove(at).3))))
    }
    async fn insert_cleanup(&mut self, c: &OltpCleanup) -> AppResult<()> {
        self.work.cleanups.push(c.clone());
        Ok(())
    }
    async fn cleanup(&mut self, job: Uuid) -> AppResult<Option<OltpCleanup>> {
        Ok(self.work.cleanups.iter().find(|c| c.job_id == job).cloned())
    }
    async fn insert_synced(&mut self, t: &SyncedTable) -> AppResult<()> {
        let w = &mut self.work.synced;
        if w.iter()
            .any(|x| x.instance_id == t.instance_id && x.target_table == t.target_table)
        {
            return Err(dup());
        }
        w.push(t.clone());
        Ok(())
    }
    async fn synced(&mut self, id: Uuid) -> AppResult<Option<SyncedTable>> {
        Ok(self.work.synced.iter().find(|x| x.id == id).cloned())
    }
    async fn list_synced(
        &mut self,
        instance: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<SyncedTable>> {
        let items = self
            .work
            .synced
            .iter()
            .filter(|x| x.instance_id == instance)
            .cloned();
        Ok(page(items, |t| t.target_table.clone(), after, limit))
    }
    async fn update_synced(&mut self, t: &SyncedTable) -> AppResult<()> {
        if let Some(x) = self.work.synced.iter_mut().find(|x| x.id == t.id) {
            *x = t.clone();
        }
        Ok(())
    }
    async fn delete_synced(&mut self, id: Uuid) -> AppResult<bool> {
        Ok(remove(&mut self.work.synced, |x| x.id == id))
    }
    async fn insert_online(
        &mut self,
        synced_table: Uuid,
        feature_table: Uuid,
        _created_by: &str,
    ) -> AppResult<()> {
        let ws = self.tenant.workspace_id;
        if self
            .work
            .online
            .iter()
            .any(|(w, _, f)| *w == ws && *f == feature_table)
        {
            return Err(dup());
        }
        self.work.online.push((ws, synced_table, feature_table));
        Ok(())
    }
    async fn online_tables(&mut self) -> AppResult<Vec<SyncedTable>> {
        let ws = self.tenant.workspace_id;
        // Like the foreign key's ON DELETE CASCADE: a deleted synced table is gone.
        let mut out: Vec<SyncedTable> = self
            .work
            .online
            .iter()
            .filter(|(w, _, _)| *w == ws)
            .filter_map(|(_, s, _)| self.work.synced.iter().find(|t| t.id == *s).cloned())
            .collect();
        out.sort_by(|a, b| a.source_table.cmp(&b.source_table));
        Ok(out)
    }
    async fn online_table(&mut self, feature_table: Uuid) -> AppResult<Option<SyncedTable>> {
        let all = self.online_tables().await?;
        Ok(all.into_iter().find(|t| t.source_table_id == feature_table))
    }
    async fn insert_feed(&mut self, f: &ChangeFeed) -> AppResult<()> {
        let w = &mut self.work.feeds;
        let clash = |x: &ChangeFeed| {
            x.target_table_id == f.target_table_id
                || (x.instance_id == f.instance_id && x.source_table == f.source_table)
        };
        if w.iter().any(clash) {
            return Err(dup());
        }
        w.push(f.clone());
        Ok(())
    }
    async fn feed(&mut self, id: Uuid) -> AppResult<Option<ChangeFeed>> {
        Ok(self.work.feeds.iter().find(|x| x.id == id).cloned())
    }
    async fn list_feeds(
        &mut self,
        instance: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<ChangeFeed>> {
        let items = self
            .work
            .feeds
            .iter()
            .filter(|x| x.instance_id == instance)
            .cloned();
        Ok(page(items, |f| f.source_table.clone(), after, limit))
    }
    async fn update_feed(&mut self, f: &ChangeFeed) -> AppResult<()> {
        if let Some(x) = self.work.feeds.iter_mut().find(|x| x.id == f.id) {
            *x = f.clone();
        }
        Ok(())
    }
    async fn delete_feed(&mut self, id: Uuid) -> AppResult<bool> {
        Ok(remove(&mut self.work.feeds, |x| x.id == id))
    }
}
