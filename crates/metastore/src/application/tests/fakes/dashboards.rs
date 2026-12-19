//! In-memory DashboardRepository (migration 0040), scoped to the unit of
//! work's workspace like the RLS policy.

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use crate::domain::dashboards::{Dashboard, DashboardKey, DashboardLevel};
use crate::ports::DashboardRepository;
use lake_kernel::application::AppResult;
use lake_kernel::ports::StoredSubject;

/// Dashboards and their ACL rows (dashboard, principal, level, subject).
#[derive(Clone, Default)]
pub struct Dashboards {
    pub defs: Vec<Dashboard>,
    pub acl: Vec<(Uuid, String, DashboardLevel, String)>,
}

#[async_trait]
impl DashboardRepository for MemUow {
    async fn insert(&mut self, d: &Dashboard) -> AppResult<()> {
        self.work.dashboards.defs.push(d.clone());
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Dashboard>> {
        let ws = self.tenant.workspace_id;
        let defs = &self.work.dashboards.defs;
        Ok(defs
            .iter()
            .find(|d| d.id == id && d.workspace_id == ws)
            .cloned())
    }

    async fn list(
        &mut self,
        after: Option<&DashboardKey>,
        limit: usize,
    ) -> AppResult<Vec<Dashboard>> {
        let ws = self.tenant.workspace_id;
        let mut rows: Vec<Dashboard> = self
            .work
            .dashboards
            .defs
            .iter()
            .filter(|d| d.workspace_id == ws)
            .filter(|d| {
                after.is_none_or(|k| (d.draft.title.as_str(), d.id) > (k.title.as_str(), k.id))
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| (&a.draft.title, a.id).cmp(&(&b.draft.title, b.id)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn update(&mut self, d: &Dashboard) -> AppResult<()> {
        if let Some(row) = self.work.dashboards.defs.iter_mut().find(|x| x.id == d.id) {
            *row = d.clone();
        }
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        let all = &mut self.work.dashboards;
        all.defs.retain(|d| d.id != id);
        all.acl.retain(|a| a.0 != id);
        Ok(())
    }

    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, DashboardLevel)>> {
        let mut rows: Vec<(String, DashboardLevel)> = self
            .work
            .dashboards
            .acl
            .iter()
            .filter(|a| a.0 == id)
            .map(|a| (a.1.clone(), a.2))
            .collect();
        rows.sort();
        Ok(rows)
    }

    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: DashboardLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let acl = &mut self.work.dashboards.acl;
        if acl
            .iter()
            .any(|a| a.0 == id && a.1 == principal && a.2 == level)
        {
            return Ok(false);
        }
        acl.push((id, principal.to_string(), level, subject.to_string()));
        Ok(true)
    }

    async fn acl_remove(
        &mut self,
        id: Uuid,
        principal: &str,
        level: DashboardLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let acl = &mut self.work.dashboards.acl;
        let Some(pos) = acl
            .iter()
            .position(|a| a.0 == id && a.1 == principal && a.2 == level)
        else {
            return Ok(None);
        };
        Ok(Some(StoredSubject(Some(acl.remove(pos).3))))
    }
}
