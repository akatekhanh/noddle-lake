//! In-memory workspace, group and mart repositories.

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use super::repos::{dup, page};
use crate::application::AppResult;
use crate::domain::{AdminLevel, Group, Mart, MembershipDiff, Workspace};
use crate::ports::*;

#[async_trait]
impl WorkspaceRepository for MemUow {
    async fn insert(&mut self, w: &Workspace) -> AppResult<()> {
        if self.work.workspaces.iter().any(|x| x.name == w.name) {
            return Err(dup());
        }
        self.work.workspaces.push(w.clone());
        Ok(())
    }
    async fn by_id(&mut self, id: Uuid) -> AppResult<Option<Workspace>> {
        Ok(self.work.workspaces.iter().find(|w| w.id == id).cloned())
    }
    async fn by_name(&mut self, name: &str) -> AppResult<Option<Workspace>> {
        Ok(self
            .work
            .workspaces
            .iter()
            .find(|w| w.name == name)
            .cloned())
    }
    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Workspace>> {
        Ok(page(
            self.work.workspaces.iter().cloned(),
            |w| w.name.clone(),
            after,
            limit,
        ))
    }
    async fn members(&mut self, workspace: Uuid) -> AppResult<Vec<(String, AdminLevel)>> {
        let mut v: Vec<(String, AdminLevel)> = self
            .work
            .members
            .iter()
            .filter(|(w, _, _)| *w == workspace)
            .map(|(_, p, r)| (p.clone(), *r))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(v)
    }
    async fn add_member(&mut self, workspace: Uuid, p: &str, role: AdminLevel) -> AppResult<bool> {
        let row = (workspace, p.to_string(), role);
        if self.work.members.contains(&row) {
            return Ok(false);
        }
        self.work.members.push(row);
        Ok(true)
    }
    async fn remove_member(
        &mut self,
        workspace: Uuid,
        p: &str,
        role: AdminLevel,
    ) -> AppResult<bool> {
        let before = self.work.members.len();
        self.work
            .members
            .retain(|(w, x, r)| !(*w == workspace && x == p && *r == role));
        Ok(before != self.work.members.len())
    }
}

#[async_trait]
impl GroupRepository for MemUow {
    async fn list(&mut self, name: Option<&str>) -> AppResult<Vec<Group>> {
        let mut v: Vec<Group> = self
            .work
            .groups
            .iter()
            .filter(|g| name.is_none_or(|n| g.display_name == n))
            .cloned()
            .collect();
        v.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        Ok(v)
    }
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Group>> {
        Ok(self.work.groups.iter().find(|g| g.id == id).cloned())
    }
    async fn id_by_name(&mut self, name: &str) -> AppResult<Option<Uuid>> {
        Ok(self
            .work
            .groups
            .iter()
            .find(|g| g.display_name == name)
            .map(|g| g.id))
    }
    async fn insert(&mut self, g: &Group) -> AppResult<()> {
        if self
            .work
            .groups
            .iter()
            .any(|x| x.display_name == g.display_name)
        {
            return Err(dup());
        }
        self.work.groups.push(g.clone());
        Ok(())
    }
    async fn save(&mut self, g: &Group, _diff: &MembershipDiff) -> AppResult<()> {
        if let Some(x) = self.work.groups.iter_mut().find(|x| x.id == g.id) {
            *x = g.clone();
        }
        Ok(())
    }
    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        self.work.groups.retain(|g| g.id != id);
        Ok(())
    }
    async fn is_member(&mut self, principal: &str, group: Uuid) -> AppResult<bool> {
        Ok(self
            .work
            .groups
            .iter()
            .any(|g| g.id == group && g.members.contains(principal)))
    }
}

#[async_trait]
impl MartRepository for MemUow {
    async fn insert(&mut self, m: &Mart) -> AppResult<()> {
        if self
            .work
            .marts
            .iter()
            .any(|x| x.workspace_id == m.workspace_id && x.name == m.name)
        {
            return Err(dup());
        }
        self.work.marts.push(m.clone());
        Ok(())
    }
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Mart>> {
        Ok(self.work.marts.iter().find(|m| m.id == id).cloned())
    }
    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Mart>> {
        Ok(page(
            self.work.marts.iter().cloned(),
            |m| m.name.clone(),
            after,
            limit,
        ))
    }
    async fn update(&mut self, m: &Mart) -> AppResult<()> {
        if let Some(x) = self.work.marts.iter_mut().find(|x| x.id == m.id) {
            *x = m.clone();
        }
        Ok(())
    }
}
