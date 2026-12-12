//! ComputeFleet over the computes table, as role lake_scheduler (migration
//! 0010): every tenant's computes for the compute tick, attached-engine
//! sign-in and offers; and the compute admission a claim makes under the
//! job's row lock. Every write names the compute's own row (P-TENANT-01).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::computes::corrupt;
use super::db_err;
use crate::domain::compute::lifecycle::{ComputeAdmission, FleetEntry, Transition};
use crate::domain::compute::{ComputeSize, ComputeState, Engine, RunMode};
use crate::ports::{ComputeCredential, ComputeFleet, JobPlacement};
use lake_kernel::application::{AppError, AppResult};

pub struct PgComputeFleet {
    pool: PgPool,
}

impl PgComputeFleet {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`).
    pub fn new(pool: PgPool) -> Self {
        PgComputeFleet { pool }
    }
}

#[derive(sqlx::FromRow)]
struct EntryRow {
    id: Uuid,
    account_id: Uuid,
    workspace_id: Uuid,
    engine: String,
    run_mode: String,
    state: String,
    auto_stop_minutes: i32,
    running: i64,
    pending: i64,
    idle_since: DateTime<Utc>,
    last_heartbeat_at: Option<DateTime<Utc>>,
}

impl TryFrom<EntryRow> for FleetEntry {
    type Error = AppError;

    fn try_from(r: EntryRow) -> AppResult<Self> {
        Ok(FleetEntry {
            id: r.id,
            account_id: r.account_id,
            workspace_id: r.workspace_id,
            engine: Engine::parse(&r.engine).map_err(corrupt)?,
            run_mode: RunMode::parse(&r.run_mode).map_err(corrupt)?,
            state: ComputeState::parse(&r.state).map_err(corrupt)?,
            auto_stop_minutes: r.auto_stop_minutes,
            running: r.running,
            pending: r.pending,
            idle_since: r.idle_since,
            last_heartbeat_at: r.last_heartbeat_at,
        })
    }
}

/// Idle time counts from the last state change, job change or gateway
/// statement (query_history, reported by the query gateway), whichever is
/// later; finished jobs older than the state change cannot matter. A
/// statement still running counts as activity now, unless it started more
/// than STALE_RUNNING_MS ago (a gateway that died never reports its end).
const ACTIVE: &str = "SELECT c.id, c.account_id, c.workspace_id, c.engine, c.run_mode, c.state, \
     c.auto_stop_minutes, \
     count(j.id) FILTER (WHERE j.status = 'running') AS running, \
     count(j.id) FILTER (WHERE j.status = 'pending' AND j.attempt < j.max_attempts) AS pending, \
     GREATEST(c.state_changed_at, max(j.updated_at), (SELECT max(CASE \
       WHEN q.status = 'running' AND q.started_at > $1 THEN now() \
       ELSE to_timestamp((q.started_at + coalesce(q.duration_ms, 0)) / 1000.0) END) \
       FROM query_history q WHERE q.workspace_id = c.workspace_id AND q.compute_id = c.id \
       AND q.started_at > (extract(epoch FROM c.state_changed_at) * 1000)::bigint - $2)) \
     AS idle_since, c.last_heartbeat_at \
     FROM computes c LEFT JOIN jobs j ON j.compute_id = c.id \
     AND (j.status IN ('pending', 'running') OR j.updated_at > c.state_changed_at) \
     WHERE c.state <> 'stopped' GROUP BY c.id ORDER BY c.id LIMIT 10000";

/// A running statement older than this no longer keeps its compute up.
const STALE_RUNNING_MS: i64 = 2 * 60 * 60 * 1000;
/// Statements that started this long before the compute's last state
/// change may still have ended after it (a long statement).
const STATEMENT_LOOKBACK_MS: i64 = STALE_RUNNING_MS;

#[async_trait]
impl ComputeFleet for PgComputeFleet {
    async fn configured_workers(&self, account: Uuid, except: Option<Uuid>) -> AppResult<i64> {
        let (n,): (Option<i64>,) = sqlx::query_as(
            "SELECT sum(max_workers)::bigint FROM computes WHERE account_id = $1 \
             AND run_mode = 'managed' AND NOT is_default AND state IN ('starting', 'running', 'stopping') \
             AND ($2::uuid IS NULL OR id <> $2)",
        )
        .bind(account)
        .bind(except)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(n.unwrap_or(0))
    }

    async fn active(&self) -> AppResult<Vec<FleetEntry>> {
        let now_ms = Utc::now().timestamp_millis();
        let rows: Vec<EntryRow> = sqlx::query_as(ACTIVE)
            .bind(now_ms - STALE_RUNNING_MS)
            .bind(STATEMENT_LOOKBACK_MS)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(FleetEntry::try_from).collect()
    }

    async fn transition(&self, entry: &FleetEntry, t: &Transition) -> AppResult<bool> {
        let done = sqlx::query(
            "WITH moved AS (UPDATE computes SET state = $3, state_message = $4, \
             state_changed_at = now() WHERE id = $1 AND state = $2 \
             RETURNING id, account_id, workspace_id) \
             INSERT INTO compute_events (account_id, workspace_id, compute_id, at, state, message) \
             SELECT account_id, workspace_id, id, now(), $3, $4 FROM moved",
        )
        .bind(entry.id)
        .bind(entry.state.as_str())
        .bind(t.to.as_str())
        .bind(&t.message)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn sample(&self, entries: &[FleetEntry], at: DateTime<Utc>) -> AppResult<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let clamp = |n: i64| i32::try_from(n).unwrap_or(i32::MAX);
        let ids: Vec<Uuid> = entries.iter().map(|e| e.id).collect();
        let running: Vec<i32> = entries.iter().map(|e| clamp(e.running)).collect();
        let queued: Vec<i32> = entries.iter().map(|e| clamp(e.pending)).collect();
        sqlx::query(
            "INSERT INTO compute_samples (account_id, workspace_id, compute_id, at, running, queued) \
             SELECT c.account_id, c.workspace_id, c.id, $2, s.running, s.queued \
             FROM unnest($1::uuid[], $3::int[], $4::int[]) AS s(id, running, queued) \
             JOIN computes c ON c.id = s.id ON CONFLICT DO NOTHING",
        )
        .bind(ids)
        .bind(at)
        .bind(running)
        .bind(queued)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn credential(&self, client_id: Uuid) -> AppResult<Option<ComputeCredential>> {
        let row: Option<(Uuid, Uuid, Uuid, String, String, Option<String>)> = sqlx::query_as(
            "SELECT id, account_id, workspace_id, principal, engine, secret_hash FROM computes \
             WHERE client_id = $1 AND run_mode = 'attached'",
        )
        .bind(client_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        let Some((compute_id, account_id, workspace_id, principal, engine, secret_hash)) = row
        else {
            return Ok(None);
        };
        Ok(Some(ComputeCredential {
            compute_id,
            account_id,
            workspace_id,
            principal,
            engine: Engine::parse(&engine).map_err(corrupt)?,
            secret_hash,
        }))
    }

    async fn seen(&self, compute: Uuid, at: DateTime<Utc>) -> AppResult<()> {
        sqlx::query(
            "WITH old AS (SELECT id, account_id, workspace_id, state FROM computes \
             WHERE id = $1 FOR UPDATE), \
             up AS (UPDATE computes c SET last_heartbeat_at = $2, state = 'running', \
             state_message = CASE WHEN old.state = 'running' THEN c.state_message \
             ELSE 'engine connected' END, \
             state_changed_at = CASE WHEN old.state = 'running' THEN c.state_changed_at ELSE $2 END \
             FROM old WHERE c.id = old.id RETURNING c.id) \
             INSERT INTO compute_events (account_id, workspace_id, compute_id, at, state, message) \
             SELECT account_id, workspace_id, id, $2, 'running', 'engine connected' FROM old \
             WHERE state <> 'running'",
        )
        .bind(compute)
        .bind(at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn placements(&self, jobs: &[Uuid]) -> AppResult<Vec<JobPlacement>> {
        let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT j.id, c.id, c.engine FROM jobs j JOIN computes c ON c.id = j.compute_id \
             WHERE j.id = ANY($1)",
        )
        .bind(jobs)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(job_id, compute_id, engine)| {
                Ok(JobPlacement {
                    job_id,
                    compute_id,
                    engine: Engine::parse(&engine).map_err(corrupt)?,
                })
            })
            .collect()
    }
}

/// Lock the compute of the job being claimed (FOR UPDATE: claims on one
/// compute queue up here), then count its running jobs in a new statement,
/// so the count sees every claim committed before the lock was granted.
pub(super) async fn admission(
    tx: &mut Transaction<'static, Postgres>,
    job: Uuid,
) -> AppResult<Option<ComputeAdmission>> {
    let row: Option<(Uuid, String, String, String, Option<String>, i32)> = sqlx::query_as(
        "SELECT c.id, c.engine, c.run_mode, c.state, c.size, c.max_workers FROM computes c \
         WHERE c.id = (SELECT compute_id FROM jobs WHERE id = $1) FOR UPDATE",
    )
    .bind(job)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_err)?;
    let Some((compute_id, engine, run_mode, state, size, max_workers)) = row else {
        return Ok(None);
    };
    let (running,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM jobs WHERE compute_id = $1 AND status = 'running' AND id <> $2",
    )
    .bind(compute_id)
    .bind(job)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(Some(ComputeAdmission {
        compute_id,
        engine: Engine::parse(&engine).map_err(corrupt)?,
        run_mode: RunMode::parse(&run_mode).map_err(corrupt)?,
        state: ComputeState::parse(&state).map_err(corrupt)?,
        size: size
            .as_deref()
            .map(ComputeSize::parse)
            .transpose()
            .map_err(corrupt)?,
        max_workers,
        running,
    }))
}
