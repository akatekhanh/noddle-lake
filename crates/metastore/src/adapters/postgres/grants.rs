//! GrantRepository: direct grants, the source of the g_* tuples.

use async_trait::async_trait;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use lake_catalog::domain::SecurableKind;
use lake_catalog::ports::{GrantRepository, NewGrant};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Grant;
use lake_kernel::ports::StoredSubject;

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

    async fn add(&mut self, kind: SecurableKind, id: Uuid, row: NewGrant<'_>) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO grants (account_id, securable_type, securable_id, principal, privilege, granted_by, subject) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(kind.as_str())
        .bind(id)
        .bind(&row.grant.principal)
        .bind(&row.grant.privilege)
        .bind(row.granted_by)
        .bind(row.subject)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn remove(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
        grant: &Grant,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM grants WHERE securable_type = $1 AND securable_id = $2 AND principal = $3 AND privilege = $4 \
             RETURNING subject",
        )
        .bind(kind.as_str())
        .bind(id)
        .bind(&grant.principal)
        .bind(&grant.privilege)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(subject,)| StoredSubject(subject)))
    }

    async fn remove_all(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
    ) -> AppResult<Vec<(Grant, StoredSubject)>> {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "DELETE FROM grants WHERE securable_type = $1 AND securable_id = $2 \
             RETURNING principal, privilege, subject",
        )
        .bind(kind.as_str())
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(principal, privilege, subject)| {
                let grant = Grant {
                    principal,
                    privilege,
                };
                (grant, StoredSubject(subject))
            })
            .collect())
    }
}
