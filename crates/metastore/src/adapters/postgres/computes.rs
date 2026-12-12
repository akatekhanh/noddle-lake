//! ComputeRepository: computes of the calling workspace, their ACL rows,
//! timeline and samples (migration 0010; RLS scopes every statement).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::compute::{
    Compute, ComputeKind, ComputeLevel, ComputeSize, ComputeState, Engine, HealthSample, Placement,
    RunMode, StateEvent,
};
use crate::ports::{ComputeRepository, JobCounts};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::DomainError;
use lake_kernel::ports::StoredSubject;

pub(super) const COMPUTE_COLS: &str = "id, workspace_id, name, engine, kind, run_mode, placement, \
     size, max_workers, auto_stop_minutes, state, state_message, is_default, principal, client_id, \
     owner, created_at, created_by, last_heartbeat_at";

pub(super) fn corrupt(e: DomainError) -> AppError {
    AppError::internal(format!("stored compute row is invalid: {e}"))
}

#[derive(sqlx::FromRow)]
pub(super) struct ComputeRow {
    id: Uuid,
    workspace_id: Uuid,
    name: String,
    engine: String,
    kind: String,
    run_mode: String,
    placement: String,
    size: Option<String>,
    max_workers: i32,
    auto_stop_minutes: i32,
    state: String,
    state_message: Option<String>,
    is_default: bool,
    principal: Option<String>,
    client_id: Option<Uuid>,
    owner: String,
    created_at: DateTime<Utc>,
    created_by: String,
    last_heartbeat_at: Option<DateTime<Utc>>,
}

impl TryFrom<ComputeRow> for Compute {
    type Error = AppError;

    fn try_from(r: ComputeRow) -> AppResult<Self> {
        Ok(Compute {
            id: r.id,
            workspace_id: r.workspace_id,
            name: r.name,
            engine: Engine::parse(&r.engine).map_err(corrupt)?,
            kind: ComputeKind::parse(&r.kind).map_err(corrupt)?,
            run_mode: RunMode::parse(&r.run_mode).map_err(corrupt)?,
            placement: Placement::parse(&r.placement).map_err(corrupt)?,
            size: r
                .size
                .as_deref()
                .map(ComputeSize::parse)
                .transpose()
                .map_err(corrupt)?,
            max_workers: r.max_workers,
            auto_stop_minutes: r.auto_stop_minutes,
            state: ComputeState::parse(&r.state).map_err(corrupt)?,
            state_message: r.state_message,
            is_default: r.is_default,
            principal: r.principal,
            client_id: r.client_id,
            owner: r.owner,
            created_at: r.created_at,
            created_by: r.created_by,
            last_heartbeat_at: r.last_heartbeat_at,
        })
    }
}

impl PgUnitOfWork {
    async fn insert_compute(&mut self, c: &Compute, on_conflict: &str) -> AppResult<u64> {
        let sql = format!(
            "INSERT INTO computes (id, account_id, workspace_id, name, engine, kind, run_mode, \
             placement, size, max_workers, auto_stop_minutes, state, state_changed_at, is_default, \
             principal, client_id, owner, created_at, created_by) VALUES ($1, $2, $3, $4, $5, $6, \
             $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $13, $18) {on_conflict}"
        );
        let done = sqlx::query(&sql)
            .bind(c.id)
            .bind(self.tenant.account_id)
            .bind(c.workspace_id)
            .bind(&c.name)
            .bind(c.engine.as_str())
            .bind(c.kind.as_str())
            .bind(c.run_mode.as_str())
            .bind(c.placement.as_str())
            .bind(c.size.map(ComputeSize::as_str))
            .bind(c.max_workers)
            .bind(c.auto_stop_minutes)
            .bind(c.state.as_str())
            .bind(c.created_at)
            .bind(c.is_default)
            .bind(&c.principal)
            .bind(c.client_id)
            .bind(&c.owner)
            .bind(&c.created_by)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected())
    }

    /// The computes matching `filter` (no parameters, or `$1` = `id`).
    async fn one_compute(&mut self, filter: &str, id: Uuid) -> AppResult<Option<Compute>> {
        let sql = format!("SELECT {COMPUTE_COLS} FROM computes WHERE {filter}");
        let row: Option<ComputeRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(Compute::try_from).transpose()
    }
}

#[async_trait]
impl ComputeRepository for PgUnitOfWork {
    async fn insert(&mut self, c: &Compute) -> AppResult<()> {
        self.insert_compute(c, "").await.map(|_| ())
    }

    async fn insert_default(&mut self, c: &Compute) -> AppResult<bool> {
        let n = self
            .insert_compute(c, "ON CONFLICT (workspace_id) WHERE is_default DO NOTHING")
            .await?;
        Ok(n == 1)
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Compute>> {
        self.one_compute("id = $1", id).await
    }

    async fn default_compute(&mut self) -> AppResult<Option<Compute>> {
        let workspace = self.tenant.workspace_id;
        self.one_compute("is_default AND workspace_id = $1", workspace)
            .await
    }

    async fn list(
        &mut self,
        engine: Option<Engine>,
        kind: Option<ComputeKind>,
    ) -> AppResult<Vec<Compute>> {
        let sql = format!(
            "SELECT {COMPUTE_COLS} FROM computes WHERE ($1::text IS NULL OR engine = $1) \
             AND ($2::text IS NULL OR kind = $2) ORDER BY name"
        );
        let rows: Vec<ComputeRow> = sqlx::query_as(&sql)
            .bind(engine.map(Engine::as_str))
            .bind(kind.map(ComputeKind::as_str))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(Compute::try_from).collect()
    }

    async fn update(&mut self, c: &Compute) -> AppResult<()> {
        sqlx::query(
            "UPDATE computes SET name = $2, size = $3, max_workers = $4, auto_stop_minutes = $5 \
             WHERE id = $1",
        )
        .bind(c.id)
        .bind(&c.name)
        .bind(c.size.map(ComputeSize::as_str))
        .bind(c.max_workers)
        .bind(c.auto_stop_minutes)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<bool> {
        let done = sqlx::query("DELETE FROM computes WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn set_state(
        &mut self,
        id: Uuid,
        from: &[ComputeState],
        to: ComputeState,
        message: &str,
    ) -> AppResult<bool> {
        let from: Vec<&str> = from.iter().map(|s| s.as_str()).collect();
        let done = sqlx::query(
            "WITH moved AS (UPDATE computes SET state = $3, state_message = $4, \
             state_changed_at = now() WHERE id = $1 AND state = ANY($2) \
             RETURNING id, account_id, workspace_id) \
             INSERT INTO compute_events (account_id, workspace_id, compute_id, at, state, message) \
             SELECT account_id, workspace_id, id, now(), $3, $4 FROM moved",
        )
        .bind(id)
        .bind(from)
        .bind(to.as_str())
        .bind(message)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn set_secret(&mut self, id: Uuid, secret_hash: &str) -> AppResult<()> {
        sqlx::query("UPDATE computes SET secret_hash = $2 WHERE id = $1")
            .bind(id)
            .bind(secret_hash)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn job_counts(&mut self, ids: &[Uuid]) -> AppResult<Vec<JobCounts>> {
        let rows: Vec<(Uuid, i64, i64)> = sqlx::query_as(
            "SELECT compute_id, count(*) FILTER (WHERE status = 'running'), \
             count(*) FILTER (WHERE status = 'pending' AND attempt < max_attempts) \
             FROM jobs WHERE compute_id = ANY($1) GROUP BY compute_id",
        )
        .bind(ids)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(ids
            .iter()
            .map(|id| {
                rows.iter()
                    .find(|(c, _, _)| c == id)
                    .map(|(_, running, queued)| JobCounts {
                        running: *running,
                        queued: *queued,
                    })
                    .unwrap_or_default()
            })
            .collect())
    }

    async fn assign_job(&mut self, job: Uuid, compute: Uuid) -> AppResult<()> {
        sqlx::query("UPDATE jobs SET compute_id = $2 WHERE id = $1")
            .bind(job)
            .bind(compute)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn failures(&mut self, compute: Uuid, since: DateTime<Utc>) -> AppResult<i64> {
        let (n,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM jobs WHERE compute_id = $1 AND status = 'failed' \
             AND finished_at >= $2",
        )
        .bind(compute)
        .bind(since)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(n)
    }

    async fn timeline(
        &mut self,
        compute: Uuid,
        since: DateTime<Utc>,
    ) -> AppResult<Vec<StateEvent>> {
        let rows: Vec<(DateTime<Utc>, String, Option<String>)> = sqlx::query_as(
            "SELECT at, state, message FROM compute_events WHERE compute_id = $1 AND at >= $2 \
             ORDER BY at, id",
        )
        .bind(compute)
        .bind(since)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(at, state, message)| {
                Ok(StateEvent {
                    at,
                    state: ComputeState::parse(&state).map_err(corrupt)?,
                    message,
                })
            })
            .collect()
    }

    async fn samples(
        &mut self,
        compute: Uuid,
        since: DateTime<Utc>,
    ) -> AppResult<Vec<HealthSample>> {
        let rows: Vec<(DateTime<Utc>, i32, i32)> = sqlx::query_as(
            "SELECT at, running, queued FROM compute_samples WHERE compute_id = $1 AND at >= $2 \
             ORDER BY at",
        )
        .bind(compute)
        .bind(since)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(at, running, queued)| HealthSample {
                at,
                running: i64::from(running),
                queued: i64::from(queued),
            })
            .collect())
    }

    async fn acl(&mut self, compute: Uuid) -> AppResult<Vec<(String, ComputeLevel)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, level FROM compute_acl WHERE compute_id = $1 ORDER BY principal, level",
        )
        .bind(compute)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(p, l)| Ok((p, ComputeLevel::parse(&l).map_err(corrupt)?)))
            .collect()
    }

    async fn acl_add(
        &mut self,
        compute: Uuid,
        principal: &str,
        level: ComputeLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO compute_acl (account_id, workspace_id, compute_id, principal, level, \
             subject) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(compute)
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
        compute: Uuid,
        principal: &str,
        level: ComputeLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM compute_acl WHERE compute_id = $1 AND principal = $2 AND level = $3 \
             RETURNING subject",
        )
        .bind(compute)
        .bind(principal)
        .bind(level.name())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(subject,)| StoredSubject(subject)))
    }
}
