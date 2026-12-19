//! SignInRepository (users by email, subject bindings) and the account
//! picker's cross-account email index (migration 0036).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::identity::ScimUser;
use crate::ports::{SignInIndex, SignInRepository};
use lake_kernel::application::{AppError, AppResult};

type UserRow = (
    Uuid,
    String,
    Option<String>,
    Option<String>,
    bool,
    DateTime<Utc>,
);

const USER_COLUMNS: &str = "u.id, u.user_name, u.display_name, u.email, u.active, u.created_at";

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

#[async_trait]
impl SignInRepository for PgUnitOfWork {
    async fn users_by_email(&mut self, email: &str) -> AppResult<Vec<ScimUser>> {
        let rows: Vec<UserRow> = sqlx::query_as(&format!(
            "SELECT {USER_COLUMNS} FROM scim_users u \
             WHERE lower(u.user_name) = $1 OR lower(u.email) = $1 ORDER BY u.id"
        ))
        .bind(email.to_lowercase())
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(user).collect())
    }

    async fn bound_user(&mut self, issuer: &str, subject: &str) -> AppResult<Option<ScimUser>> {
        let row: Option<UserRow> = sqlx::query_as(&format!(
            "SELECT {USER_COLUMNS} FROM principal_logins l \
             JOIN scim_users u ON u.id = l.principal_id \
             WHERE l.issuer = $1 AND l.subject = $2"
        ))
        .bind(issuer)
        .bind(subject)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(user))
    }

    async fn subject_of(&mut self, user: Uuid, issuer: &str) -> AppResult<Option<String>> {
        sqlx::query_scalar(
            "SELECT subject FROM principal_logins WHERE principal_id = $1 AND issuer = $2",
        )
        .bind(user)
        .bind(issuer)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)
    }

    async fn bind(
        &mut self,
        user: Uuid,
        (issuer, subject): (&str, &str),
        at: DateTime<Utc>,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO principal_logins (account_id, principal_id, issuer, subject, bound_at) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(self.tenant.account_id)
        .bind(user)
        .bind(issuer)
        .bind(subject)
        .bind(at)
        .execute(&mut *self.tx)
        .await
        .map_err(|e| match db_err(e) {
            AppError::AlreadyExists(_) => {
                AppError::AlreadyExists("ALREADY_EXISTS: the sign-in is bound already".into())
            }
            other => other,
        })?;
        Ok(())
    }
}

/// The account picker's index, as lake_scheduler (policy sign_in).
pub struct PgSignInIndex {
    scheduler: PgPool,
}

impl PgSignInIndex {
    pub fn new(scheduler: PgPool) -> Self {
        PgSignInIndex { scheduler }
    }
}

#[async_trait]
impl SignInIndex for PgSignInIndex {
    async fn accounts_with_email(&self, email: &str) -> AppResult<Vec<Uuid>> {
        sqlx::query_scalar(
            "SELECT DISTINCT account_id FROM scim_users \
             WHERE active AND (lower(user_name) = $1 OR lower(email) = $1) ORDER BY account_id",
        )
        .bind(email.to_lowercase())
        .fetch_all(&self.scheduler)
        .await
        .map_err(db_err)
    }
}
