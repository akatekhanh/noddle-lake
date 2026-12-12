//! WorkspaceRepository: workspaces and their member rows.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::Workspace;
use crate::ports::WorkspaceRepository;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::AdminLevel;
use lake_kernel::ports::StoredSubject;

#[derive(sqlx::FromRow)]
struct WorkspaceRow {
    id: Uuid,
    name: String,
    deployment_name: String,
    created_at: DateTime<Utc>,
    created_by: String,
    data_plane_id: Option<Uuid>,
}

impl From<WorkspaceRow> for Workspace {
    fn from(r: WorkspaceRow) -> Self {
        Workspace {
            id: r.id,
            name: r.name,
            deployment_name: r.deployment_name,
            created_at: r.created_at,
            created_by: r.created_by,
            data_plane_id: r.data_plane_id,
        }
    }
}

const COLS: &str = "id, name, deployment_name, created_at, created_by, data_plane_id";

/// Unique constraint of the platform-wide deployment names (migration 0024).
const DEPLOYMENT_NAME_KEY: &str = "workspaces_deployment_name_key";

/// A taken deployment name is ALREADY_EXISTS naming it; the constraint is
/// platform-wide, so another account's workspace can hold it (row-level
/// security hides that row, the unique index does not).
fn insert_err(e: sqlx::Error, deployment_name: &str) -> AppError {
    if let sqlx::Error::Database(db) = &e
        && db.is_unique_violation()
        && db.constraint() == Some(DEPLOYMENT_NAME_KEY)
    {
        return AppError::AlreadyExists(format!(
            "ALREADY_EXISTS: deployment_name {deployment_name} is taken"
        ));
    }
    db_err(e)
}

#[async_trait]
impl WorkspaceRepository for PgUnitOfWork {
    async fn ensure_account(&mut self, name: &str) -> AppResult<()> {
        sqlx::query("INSERT INTO accounts (id, name) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING")
            .bind(self.tenant.account_id)
            .bind(name)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }
    async fn insert(&mut self, w: &Workspace) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO workspaces \
             (id, account_id, name, deployment_name, created_at, created_by, data_plane_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(w.id)
        .bind(self.tenant.account_id)
        .bind(&w.name)
        .bind(&w.deployment_name)
        .bind(w.created_at)
        .bind(&w.created_by)
        .bind(w.data_plane_id)
        .execute(&mut *self.tx)
        .await
        .map_err(|e| insert_err(e, &w.deployment_name))?;
        Ok(())
    }

    async fn usage(&mut self, since: DateTime<Utc>) -> AppResult<(i64, i64)> {
        let (total, recent): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE created_at > $1) FROM workspaces",
        )
        .bind(since)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok((total, recent))
    }

    async fn by_id(&mut self, id: Uuid) -> AppResult<Option<Workspace>> {
        let sql = format!("SELECT {COLS} FROM workspaces WHERE id = $1");
        let row: Option<WorkspaceRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn by_name(&mut self, name: &str) -> AppResult<Option<Workspace>> {
        let sql = format!("SELECT {COLS} FROM workspaces WHERE name = $1");
        let row: Option<WorkspaceRow> = sqlx::query_as(&sql)
            .bind(name)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Workspace>> {
        let sql = format!(
            "SELECT {COLS} FROM workspaces WHERE ($1::text IS NULL OR name COLLATE \"C\" > $1) \
             ORDER BY name COLLATE \"C\" LIMIT $2"
        );
        let rows: Vec<WorkspaceRow> = sqlx::query_as(&sql)
            .bind(after)
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn members(&mut self, workspace: Uuid) -> AppResult<Vec<(String, AdminLevel)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, role FROM workspace_members WHERE workspace_id = $1 ORDER BY principal, role",
        )
        .bind(workspace)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(p, r)| Ok((p, AdminLevel::parse(&r)?)))
            .collect()
    }

    async fn add_member(
        &mut self,
        workspace: Uuid,
        principal: &str,
        role: AdminLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO workspace_members (account_id, workspace_id, principal, role, subject) \
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(workspace)
        .bind(principal)
        .bind(role.name())
        .bind(subject)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn remove_member(
        &mut self,
        workspace: Uuid,
        principal: &str,
        role: AdminLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM workspace_members WHERE workspace_id = $1 AND principal = $2 AND role = $3 \
             RETURNING subject",
        )
        .bind(workspace)
        .bind(principal)
        .bind(role.name())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(subject,)| StoredSubject(subject)))
    }
}

#[async_trait]
impl lake_kernel::ports::WorkspaceDirectory for PgUnitOfWork {
    async fn workspace_exists(&mut self, id: Uuid) -> AppResult<bool> {
        Ok(WorkspaceRepository::by_id(self, id).await?.is_some())
    }
}
