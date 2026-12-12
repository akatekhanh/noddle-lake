//! In-memory AccountAdminRepository (migration 0023).

use async_trait::async_trait;

use super::MemUow;
use crate::domain::account_admin::AccountAdmin;
use crate::ports::AccountAdminRepository;
use lake_kernel::application::AppResult;

impl MemUow {
    /// This account's rows: (holder, still held).
    fn admin_rows(&mut self) -> impl Iterator<Item = &mut (uuid::Uuid, AccountAdmin, bool)> {
        let account = self.tenant.account_id;
        self.work
            .phase9
            .identity
            .account_admins
            .iter_mut()
            .filter(move |(a, _, _)| *a == account)
    }
}

#[async_trait]
impl AccountAdminRepository for MemUow {
    async fn account_admins(&mut self) -> AppResult<Vec<AccountAdmin>> {
        Ok(self
            .admin_rows()
            .filter(|(_, _, held)| *held)
            .map(|(_, a, _)| a.clone())
            .collect())
    }

    async fn lock_account_admins(&mut self) -> AppResult<()> {
        Ok(())
    }

    async fn add_account_admin(&mut self, admin: &AccountAdmin, _: &str) -> AppResult<bool> {
        if let Some(row) = self.admin_rows().find(|(_, a, _)| a == admin) {
            let changed = !row.2;
            row.2 = true;
            return Ok(changed);
        }
        let account = self.tenant.account_id;
        let rows = &mut self.work.phase9.identity.account_admins;
        rows.push((account, admin.clone(), true));
        Ok(true)
    }

    async fn remove_account_admin(&mut self, admin: &AccountAdmin, _: &str) -> AppResult<bool> {
        match self.admin_rows().find(|(_, a, held)| a == admin && *held) {
            Some(row) => {
                row.2 = false;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn seed_account_admins(
        &mut self,
        admins: &[AccountAdmin],
        by: &str,
    ) -> AppResult<Vec<AccountAdmin>> {
        for a in admins {
            if !self.admin_rows().any(|(_, x, _)| x == a) {
                self.add_account_admin(a, by).await?;
            }
        }
        let held = self.account_admins().await?;
        Ok(admins
            .iter()
            .filter(|a| held.contains(a))
            .cloned()
            .collect())
    }
}
