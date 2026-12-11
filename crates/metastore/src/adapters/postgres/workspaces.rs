//! WorkspaceRepository: workspaces and their member rows.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::application::AppResult;
use crate::domain::{AdminLevel, Workspace};
use crate::ports::{StoredSubject, WorkspaceRepository};

#[derive(sqlx::FromRow)]
struct WorkspaceRow {
    id: Uuid,
    name: String,
    created_at: DateTime<Utc>,
    created_by: String,
}

impl From<WorkspaceRow> for Workspace {
    fn from(r: WorkspaceRow) -> Self {
        Workspace {
            id: r.id,
            name: r.name,
            created_at: r.created_at,
            created_by: r.created_by,
        }
    }
}

const COLS: &str = "id, name, created_at, created_by";

#[async_trait]
impl WorkspaceRepository for PgUnitOfWork {
    async fn insert(&mut self, w: &Workspace) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO workspaces (id, account_id, name, created_at, created_by) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(w.id)
        .bind(self.tenant.account_id)
        .bind(&w.name)
        .bind(w.created_at)
        .bind(&w.created_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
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
