//! IdentityRepository: users, service principals, client secrets, roles
//! and workspace assignments (migration 0016).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::identity::{
    Assignment, ClientSecret, Entitlement, RoleGrant, ScimUser, ServicePrincipal,
};
use crate::ports::IdentityRepository;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::AdminLevel;

type UserRow = (
    Uuid,
    String,
    Option<String>,
    Option<String>,
    bool,
    DateTime<Utc>,
);
type SpRow = (Uuid, Uuid, String, bool, DateTime<Utc>, String);
type SecretRow = (Uuid, Uuid, String, String, DateTime<Utc>, DateTime<Utc>);

const USERS: &str = "SELECT id, user_name, display_name, email, active, created_at FROM scim_users";
const SPS: &str = "SELECT id, application_id, display_name, active, created_at, created_by \
     FROM service_principals";

fn user((id, user_name, display_name, email, active, created_at): UserRow) -> ScimUser {
    ScimUser {
        id,
        user_name,
        display_name,
        email,
        active,
        created_at,
    }
}

fn sp(
    (id, application_id, display_name, active, created_at, created_by): SpRow,
) -> ServicePrincipal {
    ServicePrincipal {
        id,
        application_id,
        display_name,
        active,
        created_at,
        created_by,
    }
}

fn corrupt(what: &str) -> AppError {
    AppError::internal(format!("stored {what} is unreadable"))
}

#[async_trait]
impl IdentityRepository for PgUnitOfWork {
    async fn users(&mut self) -> AppResult<Vec<ScimUser>> {
        let rows: Vec<UserRow> = sqlx::query_as(&format!("{USERS} ORDER BY user_name"))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(user).collect())
    }

    async fn user(&mut self, id: Uuid) -> AppResult<Option<ScimUser>> {
        let row: Option<UserRow> = sqlx::query_as(&format!("{USERS} WHERE id = $1"))
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(user))
    }

    async fn user_by_name(&mut self, name: &str) -> AppResult<Option<ScimUser>> {
        let row: Option<UserRow> = sqlx::query_as(&format!("{USERS} WHERE user_name = $1"))
            .bind(name)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(user))
    }

    async fn insert_user(&mut self, u: &ScimUser) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO scim_users (id, account_id, user_name, display_name, active, created_at, \
             email) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(u.id)
        .bind(self.tenant.account_id)
        .bind(&u.user_name)
        .bind(&u.display_name)
        .bind(u.active)
        .bind(u.created_at)
        .bind(&u.email)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn update_user(&mut self, u: &ScimUser) -> AppResult<()> {
        sqlx::query(
            "UPDATE scim_users SET display_name = $2, active = $3, email = $4 WHERE id = $1",
        )
        .bind(u.id)
        .bind(&u.display_name)
        .bind(u.active)
        .bind(&u.email)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_user(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM scim_users WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn service_principals(&mut self) -> AppResult<Vec<ServicePrincipal>> {
        let rows: Vec<SpRow> = sqlx::query_as(&format!("{SPS} ORDER BY display_name, id"))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(sp).collect())
    }

    async fn service_principal(&mut self, id: Uuid) -> AppResult<Option<ServicePrincipal>> {
        let row: Option<SpRow> = sqlx::query_as(&format!("{SPS} WHERE id = $1"))
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(sp))
    }

    async fn sp_by_application(&mut self, app: Uuid) -> AppResult<Option<ServicePrincipal>> {
        let row: Option<SpRow> = sqlx::query_as(&format!("{SPS} WHERE application_id = $1"))
            .bind(app)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(sp))
    }

    async fn insert_sp(&mut self, s: &ServicePrincipal) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO service_principals (id, account_id, application_id, display_name, active, \
             created_at, created_by) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(s.id)
        .bind(self.tenant.account_id)
        .bind(s.application_id)
        .bind(&s.display_name)
        .bind(s.active)
        .bind(s.created_at)
        .bind(&s.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn update_sp(&mut self, s: &ServicePrincipal) -> AppResult<()> {
        sqlx::query("UPDATE service_principals SET display_name = $2, active = $3 WHERE id = $1")
            .bind(s.id)
            .bind(&s.display_name)
            .bind(s.active)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn delete_sp(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM service_principals WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn secrets(&mut self, sp: Uuid) -> AppResult<Vec<ClientSecret>> {
        let rows: Vec<SecretRow> = sqlx::query_as(
            "SELECT id, sp_id, hash, hint, created_at, expires_at FROM sp_secrets \
             WHERE sp_id = $1 ORDER BY created_at, id",
        )
        .bind(sp)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(
                |(id, sp_id, hash, hint, created_at, expires_at)| ClientSecret {
                    id,
                    sp_id,
                    hash,
                    hint,
                    created_at,
                    expires_at,
                },
            )
            .collect())
    }

    async fn insert_secret(&mut self, s: &ClientSecret) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO sp_secrets (id, account_id, sp_id, hash, hint, created_at, expires_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(s.id)
        .bind(self.tenant.account_id)
        .bind(s.sp_id)
        .bind(&s.hash)
        .bind(&s.hint)
        .bind(s.created_at)
        .bind(s.expires_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_secret(&mut self, sp: Uuid, id: Uuid) -> AppResult<bool> {
        let done = sqlx::query("DELETE FROM sp_secrets WHERE sp_id = $1 AND id = $2")
            .bind(sp)
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }

    async fn roles(&mut self, target: Uuid) -> AppResult<Vec<RoleGrant>> {
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT role, principal, subject FROM identity_roles WHERE target_id = $1 \
             ORDER BY role, principal",
        )
        .bind(target)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(role, principal, subject)| {
                Ok(RoleGrant {
                    target,
                    role: AdminLevel::parse(&role).map_err(|_| corrupt("role"))?,
                    principal,
                    subject,
                })
            })
            .collect()
    }

    async fn replace_roles(&mut self, target: Uuid, roles: &[RoleGrant]) -> AppResult<()> {
        sqlx::query("DELETE FROM identity_roles WHERE target_id = $1")
            .bind(target)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        for r in roles {
            sqlx::query(
                "INSERT INTO identity_roles (account_id, target_id, role, principal, subject) \
                 VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
            )
            .bind(self.tenant.account_id)
            .bind(target)
            .bind(r.role.name())
            .bind(&r.principal)
            .bind(&r.subject)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        }
        Ok(())
    }

    async fn assignments(&mut self, workspace: Uuid) -> AppResult<Vec<Assignment>> {
        let rows: Vec<(String, String, Vec<String>)> = sqlx::query_as(
            "SELECT principal, principal_type, entitlements FROM workspace_assignments \
             WHERE workspace_id = $1 ORDER BY principal",
        )
        .bind(workspace)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(principal, principal_type, raw)| {
                let entitlements = raw
                    .iter()
                    .map(|e| Entitlement::parse(e).map_err(|_| corrupt("entitlement")))
                    .collect::<AppResult<_>>()?;
                Ok(Assignment {
                    workspace_id: workspace,
                    principal,
                    principal_type,
                    entitlements,
                })
            })
            .collect()
    }

    async fn put_assignment(&mut self, a: &Assignment) -> AppResult<()> {
        let names: Vec<&str> = a.entitlements.iter().map(|e| e.as_str()).collect();
        sqlx::query(
            "INSERT INTO workspace_assignments (account_id, workspace_id, principal, principal_type, \
             entitlements) VALUES ($1, $2, $3, $4, $5) ON CONFLICT (workspace_id, principal) \
             DO UPDATE SET principal_type = $4, entitlements = $5",
        )
        .bind(self.tenant.account_id)
        .bind(a.workspace_id)
        .bind(&a.principal)
        .bind(&a.principal_type)
        .bind(&names)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_assignment(&mut self, workspace: Uuid, principal: &str) -> AppResult<bool> {
        let done = sqlx::query(
            "DELETE FROM workspace_assignments WHERE workspace_id = $1 AND principal = $2",
        )
        .bind(workspace)
        .bind(principal)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }

    async fn has_assignments(&mut self, workspace: Uuid) -> AppResult<bool> {
        let (n,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM workspace_assignments WHERE workspace_id = $1")
                .bind(workspace)
                .fetch_one(&mut *self.tx)
                .await
                .map_err(db_err)?;
        Ok(n > 0)
    }
}
