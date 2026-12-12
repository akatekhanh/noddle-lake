//! AuditLog over audit_events (migration 0008), as role lake_app: it may
//! insert and select, never update (a trigger refuses it for every role)
//! nor delete (no grant). Every statement runs in a transaction bound to
//! the event's account, under forced row-level security (P-TENANT-01).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgPool, Postgres, QueryBuilder};
use uuid::Uuid;

use super::{db_err, tenant_tx};
use crate::domain::{AuditEvent, AuditQuery, Outcome};
use crate::ports::AuditLog;
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

pub(super) const AUDIT_COLS: &str = "event_id, event_time, account_id, workspace_id, principal, internal, \
     job_id, source_address, user_agent, service, action, method, path, status_code, error_code, request_params";

#[derive(sqlx::FromRow)]
pub(super) struct AuditRow {
    event_id: Uuid,
    event_time: DateTime<Utc>,
    account_id: Uuid,
    workspace_id: Option<Uuid>,
    principal: Option<String>,
    internal: bool,
    job_id: Option<Uuid>,
    source_address: Option<String>,
    user_agent: Option<String>,
    service: String,
    action: String,
    method: String,
    path: String,
    status_code: i32,
    error_code: Option<String>,
    request_params: Option<Value>,
}

impl From<AuditRow> for AuditEvent {
    fn from(r: AuditRow) -> Self {
        AuditEvent {
            event_id: r.event_id,
            event_time: r.event_time,
            account_id: r.account_id,
            workspace_id: r.workspace_id,
            principal: r.principal,
            internal: r.internal,
            job_id: r.job_id,
            source_address: r.source_address,
            user_agent: r.user_agent,
            service: r.service,
            action: r.action,
            method: r.method,
            path: r.path,
            status_code: r.status_code,
            error_code: r.error_code,
            request_params: r.request_params,
        }
    }
}

pub struct PgAuditLog {
    pool: PgPool,
}

impl PgAuditLog {
    /// `pool` must run as lake_app (see `connect`).
    pub fn new(pool: PgPool) -> Self {
        PgAuditLog { pool }
    }
}

fn tenant(account: Uuid) -> Tenant {
    Tenant {
        account_id: account,
        workspace_id: Uuid::nil(),
    }
}

/// The listing's filters as SQL, each only when given, so the indexes on
/// (account, [workspace | principal | action,] event_time, event_id) serve it.
fn push_filters(qb: &mut QueryBuilder<'_, Postgres>, q: &AuditQuery) {
    if let Some(w) = q.workspace_id {
        qb.push(" AND workspace_id = ").push_bind(w);
    }
    if let Some(p) = &q.principal {
        qb.push(" AND principal = ").push_bind(p.clone());
    }
    if let Some(a) = &q.action {
        qb.push(" AND action = ").push_bind(a.clone());
    }
    match q.outcome {
        Some(Outcome::Success) => {
            qb.push(" AND status_code < 400");
        }
        Some(Outcome::Failure) => {
            qb.push(" AND status_code >= 400");
        }
        None => {}
    }
    if let Some(start) = q.start {
        qb.push(" AND event_time >= ").push_bind(start);
    }
    if let Some(end) = q.end {
        qb.push(" AND event_time < ").push_bind(end);
    }
    if let Some(k) = q.after {
        qb.push(" AND (event_time, event_id) < (")
            .push_bind(k.event_time)
            .push(", ")
            .push_bind(k.event_id)
            .push(")");
    }
}

#[async_trait]
impl AuditLog for PgAuditLog {
    async fn record(&self, e: &AuditEvent) -> AppResult<()> {
        let mut tx = tenant_tx(&self.pool, tenant(e.account_id)).await?;
        let sql = format!(
            "INSERT INTO audit_events ({AUDIT_COLS}) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)"
        );
        sqlx::query(&sql)
            .bind(e.event_id)
            .bind(e.event_time)
            .bind(e.account_id)
            .bind(e.workspace_id)
            .bind(&e.principal)
            .bind(e.internal)
            .bind(e.job_id)
            .bind(&e.source_address)
            .bind(&e.user_agent)
            .bind(&e.service)
            .bind(&e.action)
            .bind(&e.method)
            .bind(&e.path)
            .bind(e.status_code)
            .bind(&e.error_code)
            .bind(&e.request_params)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)
    }

    async fn list(&self, account: Uuid, q: &AuditQuery) -> AppResult<Vec<AuditEvent>> {
        let mut tx = tenant_tx(&self.pool, tenant(account)).await?;
        let mut qb = QueryBuilder::<Postgres>::new(format!(
            "SELECT {AUDIT_COLS} FROM audit_events WHERE account_id = "
        ));
        qb.push_bind(account);
        push_filters(&mut qb, q);
        qb.push(" ORDER BY event_time DESC, event_id DESC LIMIT ")
            .push_bind(i64::try_from(q.limit).unwrap_or(i64::MAX));
        let rows: Vec<AuditRow> = qb
            .build_query_as()
            .fetch_all(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(rows.into_iter().map(AuditEvent::from).collect())
    }
}
