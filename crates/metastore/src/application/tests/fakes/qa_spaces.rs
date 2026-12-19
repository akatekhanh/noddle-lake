//! In-memory QaSpaceRepository (migration 0043), scoped to the unit of
//! work's workspace like the RLS policy.

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use crate::domain::qa_spaces::{QaSpace, QaSpaceKey, QaSpaceLevel};
use crate::ports::QaSpaceRepository;
use lake_kernel::application::AppResult;
use lake_kernel::ports::StoredSubject;

/// Q&A spaces and their ACL rows (space, principal, level, subject).
#[derive(Clone, Default)]
pub struct QaSpaces {
    pub defs: Vec<QaSpace>,
    pub acl: Vec<(Uuid, String, QaSpaceLevel, String)>,
}

#[async_trait]
impl QaSpaceRepository for MemUow {
    async fn insert(&mut self, d: &QaSpace) -> AppResult<()> {
        self.work.qa_spaces.defs.push(d.clone());
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<QaSpace>> {
        let ws = self.tenant.workspace_id;
        let defs = &self.work.qa_spaces.defs;
        Ok(defs
            .iter()
            .find(|d| d.id == id && d.workspace_id == ws)
            .cloned())
    }

    async fn list(&mut self, after: Option<&QaSpaceKey>, limit: usize) -> AppResult<Vec<QaSpace>> {
        let ws = self.tenant.workspace_id;
        let mut rows: Vec<QaSpace> = self
            .work
            .qa_spaces
            .defs
            .iter()
            .filter(|d| d.workspace_id == ws)
            .filter(|d| {
                after.is_none_or(|k| (d.definition.title.as_str(), d.id) > (k.title.as_str(), k.id))
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| (&a.definition.title, a.id).cmp(&(&b.definition.title, b.id)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn update(&mut self, d: &QaSpace) -> AppResult<()> {
        if let Some(row) = self.work.qa_spaces.defs.iter_mut().find(|x| x.id == d.id) {
            *row = d.clone();
        }
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        let all = &mut self.work.qa_spaces;
        all.defs.retain(|d| d.id != id);
        all.acl.retain(|a| a.0 != id);
        Ok(())
    }

    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, QaSpaceLevel)>> {
        let mut rows: Vec<(String, QaSpaceLevel)> = self
            .work
            .qa_spaces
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
        level: QaSpaceLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let acl = &mut self.work.qa_spaces.acl;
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
        level: QaSpaceLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let acl = &mut self.work.qa_spaces.acl;
        let Some(pos) = acl
            .iter()
            .position(|a| a.0 == id && a.1 == principal && a.2 == level)
        else {
            return Ok(None);
        };
        Ok(Some(StoredSubject(Some(acl.remove(pos).3))))
    }
}
