//! In-memory AI repository (phase 10), scoped to the unit of work's tenant.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Mem, MemUow};
use crate::domain::ai::{
    FeatureTable, IndexStatus, ServingEndpoint, ServingLevel, UsageEvent, VectorEndpoint,
    VectorIndex, VectorLevel,
};
use crate::ports::AiRepository;
use crate::ports::ai::AclRow;
use lake_kernel::application::{AppError, AppResult};

/// What the fakes keep of the AI context.
#[derive(Clone, Default)]
pub struct Ai {
    pub endpoints: Vec<ServingEndpoint>,
    /// (endpoint, principal, level, stored subject)
    pub endpoint_acl: Vec<(Uuid, String, ServingLevel, String)>,
    pub usage: Vec<UsageEvent>,
    pub vector_endpoints: Vec<VectorEndpoint>,
    pub vector_acl: Vec<(Uuid, String, VectorLevel, String)>,
    pub indexes: Vec<VectorIndex>,
    /// (account, feature table)
    pub features: Vec<(Uuid, FeatureTable)>,
}

fn exists() -> AppError {
    AppError::AlreadyExists("ALREADY_EXISTS: an object with that name already exists".into())
}

/// A vector_sync completion on the index of workspace `ws`.
pub fn synced(mem: &mut Mem, (ws, index): (Uuid, Uuid), snapshot: i64, rows: i64) {
    if let Some(i) = mem
        .ai
        .indexes
        .iter_mut()
        .find(|i| i.id == index && i.workspace_id == ws)
    {
        i.status = IndexStatus::Online;
        i.last_synced_snapshot = Some(snapshot);
        i.indexed_rows = rows;
    }
}

#[async_trait]
impl AiRepository for MemUow {
    async fn insert_endpoint(&mut self, e: &ServingEndpoint) -> AppResult<()> {
        let ws = self.tenant.workspace_id;
        let ai = &mut self.work.ai;
        if ai
            .endpoints
            .iter()
            .any(|x| x.workspace_id == ws && x.name == e.name)
        {
            return Err(exists());
        }
        ai.endpoints.push(e.clone());
        Ok(())
    }

    async fn endpoint_by_name(&mut self, name: &str) -> AppResult<Option<ServingEndpoint>> {
        let ws = self.tenant.workspace_id;
        let ai = &self.work.ai;
        Ok(ai
            .endpoints
            .iter()
            .find(|e| e.workspace_id == ws && e.name == name)
            .cloned())
    }

    async fn endpoints(&mut self) -> AppResult<Vec<ServingEndpoint>> {
        let ws = self.tenant.workspace_id;
        let mut out: Vec<_> = self
            .work
            .ai
            .endpoints
            .iter()
            .filter(|e| e.workspace_id == ws)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    async fn update_endpoint(&mut self, e: &ServingEndpoint) -> AppResult<()> {
        if let Some(x) = self.work.ai.endpoints.iter_mut().find(|x| x.id == e.id) {
            *x = e.clone();
        }
        Ok(())
    }

    async fn delete_endpoint(&mut self, id: Uuid) -> AppResult<bool> {
        let ai = &mut self.work.ai;
        let before = ai.endpoints.len();
        ai.endpoints.retain(|e| e.id != id);
        ai.endpoint_acl.retain(|a| a.0 != id);
        ai.usage.retain(|u| u.endpoint_id != id);
        Ok(ai.endpoints.len() < before)
    }

    async fn endpoint_by_id(&mut self, id: Uuid) -> AppResult<Option<ServingEndpoint>> {
        let ws = self.tenant.workspace_id;
        let ai = &self.work.ai;
        Ok(ai
            .endpoints
            .iter()
            .find(|e| e.workspace_id == ws && e.id == id)
            .cloned())
    }

    async fn put_endpoint_acl(&mut self, id: Uuid, row: AclRow<ServingLevel>) -> AppResult<bool> {
        let acl = &mut self.work.ai.endpoint_acl;
        if acl
            .iter()
            .any(|a| a.0 == id && a.1 == row.0 && a.2 == row.1)
        {
            return Ok(false);
        }
        acl.push((id, row.0, row.1, row.2));
        Ok(true)
    }

    async fn remove_endpoint_acl(
        &mut self,
        id: Uuid,
        principal: &str,
        level: ServingLevel,
    ) -> AppResult<bool> {
        let acl = &mut self.work.ai.endpoint_acl;
        let before = acl.len();
        acl.retain(|a| !(a.0 == id && a.1 == principal && a.2 == level));
        Ok(acl.len() < before)
    }

    async fn endpoint_acl(&mut self, id: Uuid) -> AppResult<Vec<AclRow<ServingLevel>>> {
        Ok(self
            .work
            .ai
            .endpoint_acl
            .iter()
            .filter(|a| a.0 == id)
            .map(|a| (a.1.clone(), a.2, a.3.clone()))
            .collect())
    }

    async fn record_usage(&mut self, e: &UsageEvent) -> AppResult<()> {
        let ai = &mut self.work.ai;
        let replay = ai
            .usage
            .iter()
            .any(|u| u.endpoint_id == e.endpoint_id && u.request_id == e.request_id);
        if !replay {
            ai.usage.push(e.clone());
        }
        Ok(())
    }

    async fn usage(
        &mut self,
        endpoint: Uuid,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> AppResult<Vec<UsageEvent>> {
        let mut out: Vec<_> = self
            .work
            .ai
            .usage
            .iter()
            .filter(|u| u.endpoint_id == endpoint && u.at >= start && u.at < end)
            .cloned()
            .collect();
        out.sort_by_key(|u| u.at);
        Ok(out)
    }

    async fn insert_vector_endpoint(&mut self, e: &VectorEndpoint) -> AppResult<()> {
        let ws = self.tenant.workspace_id;
        let ai = &mut self.work.ai;
        if ai
            .vector_endpoints
            .iter()
            .any(|x| x.workspace_id == ws && x.name == e.name)
        {
            return Err(exists());
        }
        ai.vector_endpoints.push(e.clone());
        Ok(())
    }

    async fn vector_endpoint_by_name(&mut self, name: &str) -> AppResult<Option<VectorEndpoint>> {
        let ws = self.tenant.workspace_id;
        Ok(self
            .work
            .ai
            .vector_endpoints
            .iter()
            .find(|e| e.workspace_id == ws && e.name == name)
            .cloned())
    }

    async fn vector_endpoints(&mut self) -> AppResult<Vec<(VectorEndpoint, i64)>> {
        let ws = self.tenant.workspace_id;
        let ai = &self.work.ai;
        let mut out: Vec<_> = ai
            .vector_endpoints
            .iter()
            .filter(|e| e.workspace_id == ws)
            .map(|e| {
                let n = ai.indexes.iter().filter(|i| i.endpoint_id == e.id).count();
                (e.clone(), i64::try_from(n).unwrap_or(0))
            })
            .collect();
        out.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        Ok(out)
    }

    async fn delete_vector_endpoint(&mut self, id: Uuid) -> AppResult<bool> {
        let ai = &mut self.work.ai;
        let before = ai.vector_endpoints.len();
        ai.vector_endpoints.retain(|e| e.id != id);
        ai.vector_acl.retain(|a| a.0 != id);
        Ok(ai.vector_endpoints.len() < before)
    }

    async fn vector_endpoint_by_id(&mut self, id: Uuid) -> AppResult<Option<VectorEndpoint>> {
        let ws = self.tenant.workspace_id;
        Ok(self
            .work
            .ai
            .vector_endpoints
            .iter()
            .find(|e| e.workspace_id == ws && e.id == id)
            .cloned())
    }

    async fn put_vector_acl(&mut self, id: Uuid, row: AclRow<VectorLevel>) -> AppResult<bool> {
        let acl = &mut self.work.ai.vector_acl;
        if acl
            .iter()
            .any(|a| a.0 == id && a.1 == row.0 && a.2 == row.1)
        {
            return Ok(false);
        }
        acl.push((id, row.0, row.1, row.2));
        Ok(true)
    }

    async fn remove_vector_acl(
        &mut self,
        id: Uuid,
        principal: &str,
        level: VectorLevel,
    ) -> AppResult<bool> {
        let acl = &mut self.work.ai.vector_acl;
        let before = acl.len();
        acl.retain(|a| !(a.0 == id && a.1 == principal && a.2 == level));
        Ok(acl.len() < before)
    }

    async fn vector_endpoint_acl(&mut self, id: Uuid) -> AppResult<Vec<AclRow<VectorLevel>>> {
        Ok(self
            .work
            .ai
            .vector_acl
            .iter()
            .filter(|a| a.0 == id)
            .map(|a| (a.1.clone(), a.2, a.3.clone()))
            .collect())
    }

    async fn insert_index(&mut self, i: &VectorIndex) -> AppResult<()> {
        let ws = self.tenant.workspace_id;
        let ai = &mut self.work.ai;
        if ai
            .indexes
            .iter()
            .any(|x| x.workspace_id == ws && x.name == i.name)
        {
            return Err(exists());
        }
        ai.indexes.push(i.clone());
        Ok(())
    }

    async fn index_by_name(&mut self, name: &str) -> AppResult<Option<VectorIndex>> {
        let ws = self.tenant.workspace_id;
        Ok(self
            .work
            .ai
            .indexes
            .iter()
            .find(|i| i.workspace_id == ws && i.name == name)
            .cloned())
    }

    async fn index_by_id(&mut self, id: Uuid) -> AppResult<Option<VectorIndex>> {
        let ws = self.tenant.workspace_id;
        Ok(self
            .work
            .ai
            .indexes
            .iter()
            .find(|i| i.workspace_id == ws && i.id == id)
            .cloned())
    }

    async fn indexes(&mut self) -> AppResult<Vec<VectorIndex>> {
        let ws = self.tenant.workspace_id;
        let mut out: Vec<_> = self
            .work
            .ai
            .indexes
            .iter()
            .filter(|i| i.workspace_id == ws)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    async fn indexes_of(&mut self, endpoint: Uuid) -> AppResult<Vec<VectorIndex>> {
        Ok(self
            .work
            .ai
            .indexes
            .iter()
            .filter(|i| i.endpoint_id == endpoint)
            .cloned()
            .collect())
    }

    async fn update_index(&mut self, i: &VectorIndex) -> AppResult<()> {
        if let Some(x) = self.work.ai.indexes.iter_mut().find(|x| x.id == i.id) {
            *x = i.clone();
        }
        Ok(())
    }

    async fn delete_index(&mut self, id: Uuid) -> AppResult<()> {
        self.work.ai.indexes.retain(|i| i.id != id);
        Ok(())
    }

    async fn insert_feature_table(&mut self, f: &FeatureTable) -> AppResult<()> {
        let account = self.tenant.account_id;
        self.work.ai.features.push((account, f.clone()));
        Ok(())
    }

    async fn feature_tables(
        &mut self,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<FeatureTable>> {
        let account = self.tenant.account_id;
        let mut out: Vec<_> = self
            .work
            .ai
            .features
            .iter()
            .filter(|(a, f)| *a == account && after.is_none_or(|x| f.full_name.as_str() > x))
            .map(|(_, f)| f.clone())
            .collect();
        out.sort_by(|a, b| a.full_name.cmp(&b.full_name));
        out.truncate(limit);
        Ok(out)
    }
}

/// The scheduler's view of every tenant's indexes (dev account in memory).
pub struct MemAiFleet(pub std::sync::Arc<std::sync::Mutex<Mem>>);

#[async_trait]
impl crate::ports::AiFleet for MemAiFleet {
    async fn continuous_indexes(
        &self,
        limit: usize,
    ) -> AppResult<Vec<(lake_kernel::domain::Tenant, Uuid)>> {
        let mem = self.0.lock().unwrap();
        let account_id = lake_kernel::domain::Tenant::dev().account_id;
        Ok(mem
            .ai
            .indexes
            .iter()
            .filter(|i| i.sync == crate::domain::ai::SyncMode::Continuous)
            .take(limit)
            .map(|i| {
                let tenant = lake_kernel::domain::Tenant {
                    account_id,
                    workspace_id: i.workspace_id,
                };
                (tenant, i.id)
            })
            .collect())
    }
}
