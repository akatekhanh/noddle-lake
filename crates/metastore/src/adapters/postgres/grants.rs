//! GrantRepository: direct grants, the source of the g_* tuples.

use async_trait::async_trait;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::application::AppResult;
use crate::domain::{Grant, SecurableKind};
use crate::ports::GrantRepository;

#[async_trait]
impl GrantRepository for PgUnitOfWork {
    async fn list(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, privilege FROM grants WHERE securable_type = $1 AND securable_id = $2 \
             ORDER BY principal, privilege",
        )
        .bind(kind.as_str())
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(principal, privilege)| Grant {
                principal,
                privilege,
            })
            .collect())
    }

    async fn add(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
        grant: &Grant,
        granted_by: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO grants (account_id, securable_type, securable_id, principal, privilege, granted_by) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(kind.as_str())
        .bind(id)
        .bind(&grant.principal)
        .bind(&grant.privilege)
        .bind(granted_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn remove(&mut self, kind: SecurableKind, id: Uuid, grant: &Grant) -> AppResult<bool> {
        let done = sqlx::query(
            "DELETE FROM grants WHERE securable_type = $1 AND securable_id = $2 AND principal = $3 AND privilege = $4",
        )
        .bind(kind.as_str())
        .bind(id)
        .bind(&grant.principal)
        .bind(&grant.privilege)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn remove_all(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "DELETE FROM grants WHERE securable_type = $1 AND securable_id = $2 RETURNING principal, privilege",
        )
        .bind(kind.as_str())
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(principal, privilege)| Grant {
                principal,
                privilege,
            })
            .collect())
    }
}
