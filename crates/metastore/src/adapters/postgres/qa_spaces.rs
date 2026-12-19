//! QaSpaceRepository: qa_spaces and qa_space_acl (migration 0043; RLS
//! scopes every statement to the tenant's workspace).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::qa_spaces::{Definition, QaSpace, QaSpaceKey, QaSpaceLevel};
use crate::ports::QaSpaceRepository;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::StoredSubject;

const COLS: &str =
    "id, workspace_id, owner, definition, created_at, created_by, updated_at, updated_by";

fn corrupt(e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("stored Q&A space row is invalid: {e}"))
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    workspace_id: Uuid,
    owner: String,
    definition: Value,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: DateTime<Utc>,
    updated_by: String,
}

impl Row {
    fn into_domain(self) -> AppResult<QaSpace> {
        Ok(QaSpace {
            id: self.id,
            workspace_id: self.workspace_id,
            owner: self.owner,
            definition: serde_json::from_value(self.definition).map_err(corrupt)?,
            created_at: self.created_at,
            created_by: self.created_by,
            updated_at: self.updated_at,
            updated_by: self.updated_by,
        })
    }
}

fn doc(d: &Definition) -> AppResult<Value> {
    serde_json::to_value(d).map_err(|e| AppError::internal(e.to_string()))
}

#[async_trait]
impl QaSpaceRepository for PgUnitOfWork {
    async fn insert(&mut self, s: &QaSpace) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO qa_spaces (id, account_id, workspace_id, title, owner, definition, \
                 created_at, created_by, updated_at, updated_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(s.id)
        .bind(self.tenant.account_id)
        .bind(s.workspace_id)
        .bind(&s.definition.title)
        .bind(&s.owner)
        .bind(doc(&s.definition)?)
        .bind(s.created_at)
        .bind(&s.created_by)
        .bind(s.updated_at)
        .bind(&s.updated_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<QaSpace>> {
        let sql = format!("SELECT {COLS} FROM qa_spaces WHERE id = $1");
        let row: Option<Row> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(Row::into_domain).transpose()
    }

    async fn list(&mut self, after: Option<&QaSpaceKey>, n: usize) -> AppResult<Vec<QaSpace>> {
        let sql = format!(
            "SELECT {COLS} FROM qa_spaces \
             WHERE ($1::text IS NULL OR (title, id) > ($1::text, $2::uuid)) \
             ORDER BY title, id LIMIT $3"
        );
        let rows: Vec<Row> = sqlx::query_as(&sql)
            .bind(after.map(|k| k.title.clone()))
            .bind(after.map(|k| k.id))
            .bind(limit(n))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(Row::into_domain).collect()
    }

    async fn update(&mut self, s: &QaSpace) -> AppResult<()> {
        sqlx::query(
            "UPDATE qa_spaces SET title = $2, definition = $3, updated_at = $4, updated_by = $5 \
             WHERE id = $1",
        )
        .bind(s.id)
        .bind(&s.definition.title)
        .bind(doc(&s.definition)?)
        .bind(s.updated_at)
        .bind(&s.updated_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM qa_spaces WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, QaSpaceLevel)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, level FROM qa_space_acl WHERE space_id = $1 ORDER BY principal, level",
        )
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(p, l)| Ok((p, QaSpaceLevel::parse(&l)?)))
            .collect()
    }

    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: QaSpaceLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO qa_space_acl (account_id, workspace_id, space_id, principal, level, subject) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(id)
        .bind(principal)
        .bind(level.name())
        .bind(subject)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn acl_remove(
        &mut self,
        id: Uuid,
        principal: &str,
        level: QaSpaceLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM qa_space_acl WHERE space_id = $1 AND principal = $2 AND level = $3 RETURNING subject",
        )
        .bind(id)
        .bind(principal)
        .bind(level.name())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(subject,)| StoredSubject(subject)))
    }
}
