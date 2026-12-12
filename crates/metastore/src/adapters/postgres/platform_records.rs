//! StaffRecords over platform_audit, support_access, account_closures and
//! platform_notices (migration 0026), in schema `platform`: run as
//! lake_platform (see `connect_platform`), the one role with grants there;
//! every statement names its account.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::domain::platform_ops::lifecycle::{Closure, ClosureState};
use crate::domain::platform_ops::notices::{Notice, NoticeKind};
use crate::domain::platform_ops::staff::{StaffAction, StaffRole};
use crate::domain::platform_ops::support::{SupportAccess, SupportState};
use crate::ports::platform_ops::{StaffActions, StaffRecords};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::DomainError;

pub struct PgStaffRecords {
    pool: PgPool,
}

impl PgStaffRecords {
    /// `pool` must run as lake_platform.
    pub fn new(pool: PgPool) -> Self {
        PgStaffRecords { pool }
    }
}

fn corrupt(e: DomainError) -> AppError {
    AppError::internal(format!("stored platform record is invalid: {e}"))
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[derive(sqlx::FromRow)]
struct ActionRow {
    seq: i64,
    id: Uuid,
    at: DateTime<Utc>,
    actor: String,
    roles: Vec<String>,
    action: String,
    account_id: Option<Uuid>,
    target: Option<String>,
    before: Option<Value>,
    after: Option<Value>,
}

const SUPPORT_COLS: &str = "id, account_id, requested_by, reason, duration_hours, state, \
     requested_at, decided_by, decided_at, expires_at, revoked_by, revoked_at";

#[derive(sqlx::FromRow)]
struct SupportRow {
    id: Uuid,
    account_id: Uuid,
    requested_by: String,
    reason: String,
    duration_hours: i32,
    state: String,
    requested_at: DateTime<Utc>,
    decided_by: Option<String>,
    decided_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    revoked_by: Option<String>,
    revoked_at: Option<DateTime<Utc>>,
}

impl TryFrom<SupportRow> for SupportAccess {
    type Error = AppError;
    fn try_from(r: SupportRow) -> AppResult<Self> {
        Ok(SupportAccess {
            id: r.id,
            account_id: r.account_id,
            requested_by: r.requested_by,
            reason: r.reason,
            duration_hours: r.duration_hours,
            state: SupportState::parse(&r.state).map_err(corrupt)?,
            requested_at: r.requested_at,
            decided_by: r.decided_by,
            decided_at: r.decided_at,
            expires_at: r.expires_at,
            revoked_by: r.revoked_by,
            revoked_at: r.revoked_at,
        })
    }
}

const CLOSURE_COLS: &str = "account_id, state, reason, requested_by, requested_at, confirmed_by, \
     confirmed_at, export_ends_at, deleted_at, purge_state, updated_at";

#[derive(sqlx::FromRow)]
struct ClosureRow {
    account_id: Uuid,
    state: String,
    reason: String,
    requested_by: String,
    requested_at: DateTime<Utc>,
    confirmed_by: Option<String>,
    confirmed_at: Option<DateTime<Utc>>,
    export_ends_at: Option<DateTime<Utc>>,
    deleted_at: Option<DateTime<Utc>>,
    purge_state: Option<String>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<ClosureRow> for Closure {
    type Error = AppError;
    fn try_from(r: ClosureRow) -> AppResult<Self> {
        Ok(Closure {
            account_id: r.account_id,
            state: ClosureState::parse(&r.state).map_err(corrupt)?,
            reason: r.reason,
            requested_by: r.requested_by,
            requested_at: r.requested_at,
            confirmed_by: r.confirmed_by,
            confirmed_at: r.confirmed_at,
            export_ends_at: r.export_ends_at,
            deleted_at: r.deleted_at,
            purge_state: r.purge_state,
            updated_at: r.updated_at,
        })
    }
}

const NOTICE_COLS: &str = "id, kind, title, body, account_ids, starts_at, ends_at, created_by, \
     created_at, withdrawn_at";

#[derive(sqlx::FromRow)]
struct NoticeRow {
    id: Uuid,
    kind: String,
    title: String,
    body: String,
    account_ids: Vec<Uuid>,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    created_by: String,
    created_at: DateTime<Utc>,
    withdrawn_at: Option<DateTime<Utc>>,
}

impl TryFrom<NoticeRow> for Notice {
    type Error = AppError;
    fn try_from(r: NoticeRow) -> AppResult<Self> {
        Ok(Notice {
            id: r.id,
            kind: NoticeKind::parse(&r.kind).map_err(corrupt)?,
            title: r.title,
            body: r.body,
            account_ids: r.account_ids,
            starts_at: r.starts_at,
            ends_at: r.ends_at,
            created_by: r.created_by,
            created_at: r.created_at,
            withdrawn_at: r.withdrawn_at,
        })
    }
}

#[async_trait]
impl StaffRecords for PgStaffRecords {
    async fn record_action(&self, a: &StaffAction) -> AppResult<()> {
        let roles: Vec<&str> = a.roles.iter().map(|r| r.as_str()).collect();
        sqlx::query(
            "INSERT INTO platform.platform_audit (id, at, actor, roles, action, account_id, target, before, after) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(a.id)
        .bind(a.at)
        .bind(&a.actor)
        .bind(roles)
        .bind(&a.action)
        .bind(a.account_id)
        .bind(a.target.as_deref())
        .bind(a.before.clone())
        .bind(a.after.clone())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn actions(
        &self,
        account: Option<Uuid>,
        actor: Option<&str>,
        before_seq: Option<i64>,
        n: usize,
    ) -> AppResult<StaffActions> {
        let rows: Vec<ActionRow> = sqlx::query_as(
            "SELECT seq, id, at, actor, roles, action, account_id, target, before, after \
             FROM platform.platform_audit WHERE ($1::uuid IS NULL OR account_id = $1) \
             AND ($2::text IS NULL OR actor = $2) AND ($3::bigint IS NULL OR seq < $3) \
             ORDER BY seq DESC LIMIT $4",
        )
        .bind(account)
        .bind(actor)
        .bind(before_seq)
        .bind(limit(n))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|r| {
                let roles = r
                    .roles
                    .iter()
                    .map(|s| StaffRole::parse(s))
                    .collect::<Result<_, _>>()
                    .map_err(corrupt)?;
                Ok((
                    r.seq,
                    StaffAction {
                        id: r.id,
                        at: r.at,
                        actor: r.actor,
                        roles,
                        action: r.action,
                        account_id: r.account_id,
                        target: r.target,
                        before: r.before,
                        after: r.after,
                    },
                ))
            })
            .collect()
    }

    async fn insert_support(&self, a: &SupportAccess) -> AppResult<()> {
        sqlx::query(&format!(
            "INSERT INTO platform.support_access ({SUPPORT_COLS}) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"
        ))
        .bind(a.id)
        .bind(a.account_id)
        .bind(&a.requested_by)
        .bind(&a.reason)
        .bind(a.duration_hours)
        .bind(a.state.as_str())
        .bind(a.requested_at)
        .bind(a.decided_by.as_deref())
        .bind(a.decided_at)
        .bind(a.expires_at)
        .bind(a.revoked_by.as_deref())
        .bind(a.revoked_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn save_support(&self, a: &SupportAccess) -> AppResult<()> {
        sqlx::query(
            "UPDATE platform.support_access SET state = $2, decided_by = $3, decided_at = $4, \
             expires_at = $5, revoked_by = $6, revoked_at = $7 WHERE id = $1",
        )
        .bind(a.id)
        .bind(a.state.as_str())
        .bind(a.decided_by.as_deref())
        .bind(a.decided_at)
        .bind(a.expires_at)
        .bind(a.revoked_by.as_deref())
        .bind(a.revoked_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn support(&self, id: Uuid) -> AppResult<Option<SupportAccess>> {
        let row: Option<SupportRow> = sqlx::query_as(&format!(
            "SELECT {SUPPORT_COLS} FROM platform.support_access WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(SupportAccess::try_from).transpose()
    }

    async fn support_list(&self, account: Option<Uuid>, n: usize) -> AppResult<Vec<SupportAccess>> {
        let rows: Vec<SupportRow> = sqlx::query_as(&format!(
            "SELECT {SUPPORT_COLS} FROM platform.support_access WHERE ($1::uuid IS NULL OR account_id = $1) \
             ORDER BY requested_at DESC, id LIMIT $2"
        ))
        .bind(account)
        .bind(limit(n))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(SupportAccess::try_from).collect()
    }

    async fn closure(&self, account: Uuid) -> AppResult<Option<Closure>> {
        let row: Option<ClosureRow> = sqlx::query_as(&format!(
            "SELECT {CLOSURE_COLS} FROM platform.account_closures WHERE account_id = $1"
        ))
        .bind(account)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(Closure::try_from).transpose()
    }

    async fn save_closure(&self, c: &Closure) -> AppResult<()> {
        sqlx::query(&format!(
            "INSERT INTO platform.account_closures ({CLOSURE_COLS}) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
             ON CONFLICT (account_id) DO UPDATE SET state = excluded.state, reason = excluded.reason, \
             requested_by = excluded.requested_by, requested_at = excluded.requested_at, \
             confirmed_by = excluded.confirmed_by, confirmed_at = excluded.confirmed_at, \
             export_ends_at = excluded.export_ends_at, deleted_at = excluded.deleted_at, \
             purge_state = excluded.purge_state, updated_at = excluded.updated_at"
        ))
        .bind(c.account_id)
        .bind(c.state.as_str())
        .bind(&c.reason)
        .bind(&c.requested_by)
        .bind(c.requested_at)
        .bind(c.confirmed_by.as_deref())
        .bind(c.confirmed_at)
        .bind(c.export_ends_at)
        .bind(c.deleted_at)
        .bind(c.purge_state.as_deref())
        .bind(c.updated_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn open_closures(&self) -> AppResult<Vec<Closure>> {
        let rows: Vec<ClosureRow> = sqlx::query_as(&format!(
            "SELECT {CLOSURE_COLS} FROM platform.account_closures WHERE state IN ('requested', 'confirmed') \
             ORDER BY requested_at"
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(Closure::try_from).collect()
    }

    async fn insert_notice(&self, n: &Notice) -> AppResult<()> {
        sqlx::query(&format!(
            "INSERT INTO platform.platform_notices ({NOTICE_COLS}) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"
        ))
        .bind(n.id)
        .bind(n.kind.as_str())
        .bind(&n.title)
        .bind(&n.body)
        .bind(&n.account_ids)
        .bind(n.starts_at)
        .bind(n.ends_at)
        .bind(&n.created_by)
        .bind(n.created_at)
        .bind(n.withdrawn_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn withdraw_notice(&self, id: Uuid, at: DateTime<Utc>) -> AppResult<bool> {
        let done = sqlx::query(
            "UPDATE platform.platform_notices SET withdrawn_at = $2 WHERE id = $1 AND withdrawn_at IS NULL",
        )
        .bind(id)
        .bind(at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn notices(&self, all: bool, now: DateTime<Utc>) -> AppResult<Vec<Notice>> {
        let rows: Vec<NoticeRow> = sqlx::query_as(&format!(
            "SELECT {NOTICE_COLS} FROM platform.platform_notices WHERE $1 OR (withdrawn_at IS NULL \
             AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)) \
             ORDER BY created_at DESC, id LIMIT 500"
        ))
        .bind(all)
        .bind(now)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(Notice::try_from).collect()
    }
}
