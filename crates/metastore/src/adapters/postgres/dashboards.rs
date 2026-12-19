//! DashboardRepository: dashboards and dashboard_acl (migration 0040; RLS
//! scopes every statement to the tenant's workspace).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::dashboards::{Dashboard, DashboardKey, DashboardLevel, Definition, Published};
use crate::ports::DashboardRepository;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::StoredSubject;

const COLS: &str = "id, workspace_id, owner, draft, published, published_at, published_by, \
                    created_at, created_by, updated_at, updated_by";

fn corrupt(e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("stored dashboard row is invalid: {e}"))
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    workspace_id: Uuid,
    owner: String,
    draft: Value,
    published: Option<Value>,
    published_at: Option<DateTime<Utc>>,
    published_by: Option<String>,
    created_at: DateTime<Utc>,
    created_by: String,
    updated_at: DateTime<Utc>,
    updated_by: String,
}

impl Row {
    fn into_domain(self) -> AppResult<Dashboard> {
        let draft: Definition = serde_json::from_value(self.draft).map_err(corrupt)?;
        let published = match (self.published, self.published_at, self.published_by) {
            (Some(doc), Some(at), Some(by)) => Some(Published {
                definition: serde_json::from_value(doc).map_err(corrupt)?,
                published_at: at,
                published_by: by,
            }),
            _ => None,
        };
        Ok(Dashboard {
            id: self.id,
            workspace_id: self.workspace_id,
            owner: self.owner,
            draft,
            published,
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

/// (published document, at, by) of a dashboard, all None before publishing.
type PublishedCols = (Option<Value>, Option<DateTime<Utc>>, Option<String>);

fn published_cols(d: &Dashboard) -> AppResult<PublishedCols> {
    Ok(match &d.published {
        Some(p) => (
            Some(doc(&p.definition)?),
            Some(p.published_at),
            Some(p.published_by.clone()),
        ),
        None => (None, None, None),
    })
}

#[async_trait]
impl DashboardRepository for PgUnitOfWork {
    async fn insert(&mut self, d: &Dashboard) -> AppResult<()> {
        let (published, at, by) = published_cols(d)?;
        sqlx::query(
            "INSERT INTO dashboards (id, account_id, workspace_id, title, owner, draft, published, \
                 published_at, published_by, created_at, created_by, updated_at, updated_by) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        )
        .bind(d.id)
        .bind(self.tenant.account_id)
        .bind(d.workspace_id)
        .bind(&d.draft.title)
        .bind(&d.owner)
        .bind(doc(&d.draft)?)
        .bind(published)
        .bind(at)
        .bind(by)
        .bind(d.created_at)
        .bind(&d.created_by)
        .bind(d.updated_at)
        .bind(&d.updated_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Dashboard>> {
        let sql = format!("SELECT {COLS} FROM dashboards WHERE id = $1");
        let row: Option<Row> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(Row::into_domain).transpose()
    }

    async fn list(&mut self, after: Option<&DashboardKey>, n: usize) -> AppResult<Vec<Dashboard>> {
        let sql = format!(
            "SELECT {COLS} FROM dashboards \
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

    async fn update(&mut self, d: &Dashboard) -> AppResult<()> {
        let (published, at, by) = published_cols(d)?;
        sqlx::query(
            "UPDATE dashboards SET title = $2, draft = $3, published = $4, published_at = $5, \
                 published_by = $6, updated_at = $7, updated_by = $8 WHERE id = $1",
        )
        .bind(d.id)
        .bind(&d.draft.title)
        .bind(doc(&d.draft)?)
        .bind(published)
        .bind(at)
        .bind(by)
        .bind(d.updated_at)
        .bind(&d.updated_by)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM dashboards WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, DashboardLevel)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, level FROM dashboard_acl WHERE dashboard_id = $1 ORDER BY principal, level",
        )
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(p, l)| Ok((p, DashboardLevel::parse(&l)?)))
            .collect()
    }

    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: DashboardLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO dashboard_acl (account_id, workspace_id, dashboard_id, principal, level, subject) \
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
        level: DashboardLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM dashboard_acl WHERE dashboard_id = $1 AND principal = $2 AND level = $3 RETURNING subject",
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
