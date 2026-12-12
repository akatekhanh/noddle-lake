//! QueryHistoryRepository over query_history (migration 0012; RLS scopes
//! every statement to the calling workspace).

use async_trait::async_trait;
use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::insights::{HistoryFilter, HistoryKey, QueryHistoryEntry};
use crate::ports::QueryHistoryRepository;
use lake_kernel::application::AppResult;

#[derive(sqlx::FromRow)]
struct Row {
    statement_id: Uuid,
    workspace_id: Uuid,
    principal: String,
    compute_id: Uuid,
    compute_name: String,
    source: String,
    statement_kind: String,
    tables: Vec<String>,
    status: String,
    error_class: Option<String>,
    started_at: i64,
    duration_ms: Option<i64>,
    rows: Option<i64>,
    bytes_read: Option<i64>,
}

impl From<Row> for QueryHistoryEntry {
    fn from(r: Row) -> Self {
        QueryHistoryEntry {
            statement_id: r.statement_id,
            workspace_id: r.workspace_id,
            principal: r.principal,
            compute_id: r.compute_id,
            compute_name: r.compute_name,
            source: r.source,
            statement_kind: r.statement_kind,
            tables: r.tables,
            status: r.status,
            error_class: r.error_class,
            started_at: r.started_at,
            duration_ms: r.duration_ms,
            rows: r.rows,
            bytes_read: r.bytes_read,
        }
    }
}

const COLS: &str = "statement_id, workspace_id, principal, compute_id, compute_name, source, \
     statement_kind, tables, status, error_class, started_at, duration_ms, rows, bytes_read";

fn filtered<'a>(
    q: &mut QueryBuilder<'a, Postgres>,
    f: &'a HistoryFilter,
    after: Option<HistoryKey>,
) {
    if let Some(c) = f.compute_id {
        q.push(" AND compute_id = ").push_bind(c);
    }
    if let Some(p) = &f.principal {
        q.push(" AND principal = ").push_bind(p);
    }
    if let Some(s) = &f.status {
        q.push(" AND status = ").push_bind(s);
    }
    if let Some(t) = f.start_time {
        q.push(" AND started_at >= ").push_bind(t);
    }
    if let Some(t) = f.end_time {
        q.push(" AND started_at < ").push_bind(t);
    }
    if let Some(d) = f.min_duration_ms {
        q.push(" AND duration_ms >= ").push_bind(d);
    }
    if let Some((at, id)) = after {
        q.push(" AND (started_at, statement_id) < (")
            .push_bind(at)
            .push(", ")
            .push_bind(id)
            .push(")");
    }
}

#[async_trait]
impl QueryHistoryRepository for PgUnitOfWork {
    async fn upsert(&mut self, entries: &[QueryHistoryEntry]) -> AppResult<()> {
        for e in entries {
            sqlx::query(
                "INSERT INTO query_history (account_id, workspace_id, statement_id, principal, \
                 compute_id, compute_name, source, statement_kind, tables, status, error_class, \
                 started_at, duration_ms, rows, bytes_read) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) \
                 ON CONFLICT (workspace_id, statement_id) DO UPDATE SET status = EXCLUDED.status, \
                 error_class = EXCLUDED.error_class, duration_ms = EXCLUDED.duration_ms, \
                 rows = EXCLUDED.rows, bytes_read = EXCLUDED.bytes_read \
                 WHERE query_history.status = 'running'",
            )
            .bind(self.tenant.account_id)
            .bind(e.workspace_id)
            .bind(e.statement_id)
            .bind(&e.principal)
            .bind(e.compute_id)
            .bind(&e.compute_name)
            .bind(&e.source)
            .bind(&e.statement_kind)
            .bind(&e.tables)
            .bind(&e.status)
            .bind(&e.error_class)
            .bind(e.started_at)
            .bind(e.duration_ms)
            .bind(e.rows)
            .bind(e.bytes_read)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        }
        Ok(())
    }

    async fn list(
        &mut self,
        filter: &HistoryFilter,
        after: Option<HistoryKey>,
        limit: usize,
    ) -> AppResult<Vec<QueryHistoryEntry>> {
        let mut q = QueryBuilder::new(format!("SELECT {COLS} FROM query_history WHERE true"));
        filtered(&mut q, filter, after);
        q.push(" ORDER BY started_at DESC, statement_id DESC LIMIT ")
            .push_bind(i64::try_from(limit).unwrap_or(i64::MAX));
        let rows: Vec<Row> = q
            .build_query_as()
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}
