//! AccountAdminRepository over `account_admins` (migration 0023): a removed
//! holder keeps its row with removed_at set.

use async_trait::async_trait;

use super::{PgUnitOfWork, db_err};
use crate::domain::account_admin::{AccountAdmin, AdminKind};
use crate::ports::AccountAdminRepository;
use lake_kernel::application::{AppError, AppResult};

fn admin((kind, principal): (String, String)) -> AppResult<AccountAdmin> {
    let kind = AdminKind::parse(&kind)
        .map_err(|_| AppError::internal("stored account admin kind is unreadable"))?;
    Ok(AccountAdmin { kind, principal })
}

#[async_trait]
impl AccountAdminRepository for PgUnitOfWork {
    async fn account_admins(&mut self) -> AppResult<Vec<AccountAdmin>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal_type, principal FROM account_admins \
             WHERE removed_at IS NULL ORDER BY created_at, principal",
        )
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(admin).collect()
    }

    async fn lock_account_admins(&mut self) -> AppResult<()> {
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtext('noddle-lake:account-admins:' || $1::text))",
        )
        .bind(self.tenant.account_id)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn add_account_admin(&mut self, a: &AccountAdmin, by: &str) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO account_admins (account_id, principal_type, principal, created_by) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (account_id, principal_type, principal) DO UPDATE \
             SET removed_at = NULL, removed_by = NULL, created_at = now(), created_by = $4 \
             WHERE account_admins.removed_at IS NOT NULL",
        )
        .bind(self.tenant.account_id)
        .bind(a.kind.as_str())
        .bind(&a.principal)
        .bind(by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }

    async fn remove_account_admin(&mut self, a: &AccountAdmin, by: &str) -> AppResult<bool> {
        let done = sqlx::query(
            "UPDATE account_admins SET removed_at = now(), removed_by = $3 \
             WHERE principal_type = $1 AND principal = $2 AND removed_at IS NULL",
        )
        .bind(a.kind.as_str())
        .bind(&a.principal)
        .bind(by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }

    async fn seed_account_admins(
        &mut self,
        admins: &[AccountAdmin],
        by: &str,
    ) -> AppResult<Vec<AccountAdmin>> {
        for a in admins {
            sqlx::query(
                "INSERT INTO account_admins (account_id, principal_type, principal, created_by) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
            )
            .bind(self.tenant.account_id)
            .bind(a.kind.as_str())
            .bind(&a.principal)
            .bind(by)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        }
        let held = self.account_admins().await?;
        Ok(admins
            .iter()
            .filter(|a| held.contains(a))
            .cloned()
            .collect())
    }
}
