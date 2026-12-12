//! In-memory tenancy registry: accounts, data planes and authorization
//! stores. Workspaces live in `Mem` (one account's, as everywhere in the
//! fakes), so usage and placement read them from there.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Mem, MemUow};
use crate::domain::data_plane::managed_plane_id;
use crate::domain::{Account, AccountStatus, Admission, DataPlane, MetastoreRecord, PlaneAgent};
use crate::ports::{
    AccountRow, AccountStore, AuthzStores, DataPlaneStore, HealthReport, MetastoreRepository,
};
use lake_kernel::application::{AppError, AppResult};

#[derive(Default)]
pub struct Registry {
    /// (account, deployment token hash)
    pub accounts: Vec<(Account, Option<String>)>,
    pub planes: Vec<DataPlane>,
    pub stores: usize,
    pub reports: Vec<(Uuid, Option<HealthReport>)>,
}

pub struct MemTenancy {
    pub reg: Mutex<Registry>,
    pub mem: Arc<Mutex<Mem>>,
}

impl MemTenancy {
    pub fn new(mem: Arc<Mutex<Mem>>) -> Self {
        MemTenancy {
            reg: Mutex::new(Registry::default()),
            mem,
        }
    }

    fn account(&self, id: Uuid) -> Option<Account> {
        let reg = self.reg.lock().unwrap();
        reg.accounts
            .iter()
            .find(|(a, _)| a.id == id)
            .map(|(a, _)| a.clone())
    }
}

#[async_trait]
impl AccountStore for MemTenancy {
    async fn get(&self, id: Uuid) -> AppResult<Option<Account>> {
        Ok(self.account(id))
    }
    async fn by_name(&self, name: &str) -> AppResult<Option<Account>> {
        let reg = self.reg.lock().unwrap();
        Ok(reg
            .accounts
            .iter()
            .find(|(a, _)| a.name == name)
            .map(|(a, _)| a.clone()))
    }
    async fn list(
        &self,
        status: Option<AccountStatus>,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<AccountRow>> {
        let reg = self.reg.lock().unwrap();
        let mut rows: Vec<AccountRow> = reg
            .accounts
            .iter()
            .filter(|(a, _)| status.is_none_or(|s| a.status == s))
            .filter(|(a, _)| after.is_none_or(|n| a.name.as_str() > n))
            .map(|(a, _)| AccountRow {
                account: a.clone(),
                workspace_count: 0,
            })
            .collect();
        rows.sort_by(|a, b| a.account.name.cmp(&b.account.name));
        rows.truncate(limit);
        Ok(rows)
    }
    async fn usage(&self, _account: Uuid, since: DateTime<Utc>) -> AppResult<(i64, i64)> {
        let mem = self.mem.lock().unwrap();
        let recent = mem
            .workspaces
            .iter()
            .filter(|w| w.created_at > since)
            .count();
        Ok((mem.workspaces.len() as i64, recent as i64))
    }
    async fn insert(&self, account: &Account, token_hash: Option<&str>) -> AppResult<()> {
        let mut reg = self.reg.lock().unwrap();
        if reg
            .accounts
            .iter()
            .any(|(a, _)| a.name == account.name || a.id == account.id)
        {
            return Err(AppError::AlreadyExists("account exists".into()));
        }
        reg.accounts
            .push((account.clone(), token_hash.map(String::from)));
        Ok(())
    }
    async fn ensure(&self, account: &Account) -> AppResult<Account> {
        if let Some(a) = self.account(account.id) {
            return Ok(a);
        }
        self.insert(account, None).await?;
        Ok(account.clone())
    }
    async fn update(&self, account: &Account) -> AppResult<()> {
        let mut reg = self.reg.lock().unwrap();
        let row = reg
            .accounts
            .iter_mut()
            .find(|(a, _)| a.id == account.id)
            .ok_or_else(|| AppError::internal("no such account"))?;
        row.0 = account.clone();
        Ok(())
    }
    async fn token_hash(&self, account: Uuid) -> AppResult<Option<String>> {
        let reg = self.reg.lock().unwrap();
        Ok(reg
            .accounts
            .iter()
            .find(|(a, _)| a.id == account)
            .and_then(|(_, h)| h.clone()))
    }
    async fn record_deployment(
        &self,
        account: Uuid,
        _at: DateTime<Utc>,
        report: Option<&HealthReport>,
    ) -> AppResult<()> {
        self.reg
            .lock()
            .unwrap()
            .reports
            .push((account, report.cloned()));
        Ok(())
    }
}

fn live(plane: &DataPlane) -> Vec<String> {
    plane
        .agents
        .iter()
        .filter(|a| !a.is_revoked())
        .map(|a| a.identity.clone())
        .collect()
}

fn registered(reg: &Registry, identity: &str) -> bool {
    reg.planes
        .iter()
        .any(|p| p.agents.iter().any(|a| a.identity == identity))
}

#[async_trait]
impl DataPlaneStore for MemTenancy {
    async fn of_account(&self, account: Uuid) -> AppResult<Vec<DataPlane>> {
        let reg = self.reg.lock().unwrap();
        Ok(reg
            .planes
            .iter()
            .filter(|p| p.account_id == Some(account))
            .cloned()
            .collect())
    }
    async fn get(&self, id: Uuid) -> AppResult<Option<DataPlane>> {
        let reg = self.reg.lock().unwrap();
        Ok(reg.planes.iter().find(|p| p.id == id).cloned())
    }
    async fn register(&self, plane: &DataPlane, _by: &str) -> AppResult<()> {
        let mut reg = self.reg.lock().unwrap();
        let taken = reg
            .planes
            .iter()
            .any(|p| p.account_id == plane.account_id && p.name == plane.name)
            || plane.agents.iter().any(|a| registered(&reg, &a.identity));
        if taken {
            return Err(AppError::AlreadyExists("plane or identity taken".into()));
        }
        reg.planes.push(plane.clone());
        Ok(())
    }
    async fn change_agents(
        &self,
        plane: &DataPlane,
        add: &[String],
        revoke: &[String],
        (_by, at): (&str, DateTime<Utc>),
    ) -> AppResult<()> {
        let mut reg = self.reg.lock().unwrap();
        if add.iter().any(|i| registered(&reg, i)) {
            return Err(AppError::AlreadyExists("identity taken".into()));
        }
        let p = reg
            .planes
            .iter_mut()
            .find(|p| p.id == plane.id)
            .ok_or_else(|| AppError::internal("no such plane"))?;
        for a in p.agents.iter_mut().filter(|a| revoke.contains(&a.identity)) {
            a.revoked_at.get_or_insert(at);
        }
        p.agents.extend(add.iter().map(|identity| PlaneAgent {
            identity: identity.clone(),
            added_at: at,
            revoked_at: None,
        }));
        Ok(())
    }
    async fn seed(&self, plane: &DataPlane, _by: &str) -> AppResult<Vec<String>> {
        let mut reg = self.reg.lock().unwrap();
        let mut skipped = Vec::new();
        let mut fresh = Vec::new();
        for a in &plane.agents {
            let owner = reg
                .planes
                .iter()
                .find(|p| p.agents.iter().any(|x| x.identity == a.identity));
            match owner {
                Some(p) if p.id != plane.id => skipped.push(a.identity.clone()),
                Some(_) => {}
                None => fresh.push(a.clone()),
            }
        }
        match reg.planes.iter_mut().find(|p| p.id == plane.id) {
            Some(p) => p.agents.extend(fresh),
            None => reg.planes.push(DataPlane {
                agents: fresh,
                ..plane.clone()
            }),
        }
        Ok(skipped)
    }
    async fn admission(&self, identity: &str) -> AppResult<Option<Admission>> {
        let reg = self.reg.lock().unwrap();
        Ok(reg
            .planes
            .iter()
            .find(|p| {
                p.agents
                    .iter()
                    .any(|a| a.identity == identity && !a.is_revoked())
            })
            .map(|p| Admission {
                data_plane_id: p.id,
                account_id: p.account_id,
            }))
    }
    async fn assign_unplaced(&self, _account: Uuid, plane: Uuid) -> AppResult<u64> {
        let mut mem = self.mem.lock().unwrap();
        let mut n = 0;
        for w in mem
            .workspaces
            .iter_mut()
            .filter(|w| w.data_plane_id.is_none())
        {
            w.data_plane_id = Some(plane);
            n += 1;
        }
        Ok(n)
    }
    async fn agents_for_workspace(
        &self,
        _account: Uuid,
        workspace: Uuid,
    ) -> AppResult<Vec<String>> {
        let plane = {
            let mem = self.mem.lock().unwrap();
            mem.workspaces
                .iter()
                .find(|w| w.id == workspace)
                .and_then(|w| w.data_plane_id)
                .unwrap_or_else(managed_plane_id)
        };
        let reg = self.reg.lock().unwrap();
        Ok(reg
            .planes
            .iter()
            .find(|p| p.id == plane)
            .map(live)
            .unwrap_or_default())
    }
}

#[async_trait]
impl AuthzStores for MemTenancy {
    async fn create_store(&self, account_name: &str) -> AppResult<String> {
        let mut reg = self.reg.lock().unwrap();
        reg.stores += 1;
        Ok(format!("store-{account_name}-{}", reg.stores))
    }
}

/// The fakes' metastore rows: the catalog's one metastore, described.
#[async_trait]
impl MetastoreRepository for MemUow {
    async fn list(&mut self) -> AppResult<Vec<MetastoreRecord>> {
        let Some(ms) = self.work.metastore.clone() else {
            return Ok(vec![]);
        };
        Ok(self.get(ms.id).await?.into_iter().collect())
    }
    async fn get(&mut self, id: Uuid) -> AppResult<Option<MetastoreRecord>> {
        if let Some(r) = self.work.metastore_records.iter().find(|r| r.id == id) {
            return Ok(Some(r.clone()));
        }
        Ok(self
            .work
            .metastore
            .as_ref()
            .filter(|m| m.id == id)
            .map(|m| MetastoreRecord {
                id: m.id,
                name: m.name.clone(),
                region: None,
                owner: None,
                owner_subject: None,
                storage_root: None,
                external_access_enabled: true,
                created_at: Utc::now(),
                created_by: None,
                updated_at: None,
            }))
    }
    async fn save(&mut self, record: &MetastoreRecord) -> AppResult<()> {
        self.work.metastore_records.retain(|r| r.id != record.id);
        self.work.metastore_records.push(record.clone());
        Ok(())
    }
    async fn catalog_count(&mut self, id: Uuid) -> AppResult<i64> {
        Ok(self
            .work
            .catalogs
            .iter()
            .filter(|c| c.metastore_id == id)
            .count() as i64)
    }
}
