//! JobRepository: job rows and their ACL rows.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::job_ai::AiUsage;
use crate::domain::{AclLevel, Job, JobKind, JobQuery, JobStatus};
use crate::ports::JobRepository;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::StoredSubject;

pub(super) const JOB_COLS: &str = "id, workspace_id, kind, status, owner, run_as, payload, attempt, max_attempts, \
     claimed_by, lease_expires_at, error, result, created_at, finished_at, ai_usage";

#[derive(sqlx::FromRow)]
pub(super) struct JobRow {
    id: Uuid,
    workspace_id: Uuid,
    kind: String,
    status: String,
    owner: String,
    run_as: String,
    payload: Value,
    attempt: i32,
    max_attempts: i32,
    claimed_by: Option<String>,
    lease_expires_at: Option<DateTime<Utc>>,
    error: Option<String>,
    result: Option<Value>,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    ai_usage: Option<Value>,
}

impl TryFrom<JobRow> for Job {
    type Error = AppError;
    fn try_from(r: JobRow) -> AppResult<Self> {
        Ok(Job {
            id: r.id,
            workspace_id: r.workspace_id,
            kind: JobKind::parse(&r.kind)?,
            status: JobStatus::parse(&r.status)?,
            owner: r.owner,
            run_as: r.run_as,
            payload: r.payload,
            attempt: r.attempt,
            max_attempts: r.max_attempts,
            claimed_by: r.claimed_by,
            lease_expires_at: r.lease_expires_at,
            error: r.error,
            result: r.result,
            created_at: r.created_at,
            finished_at: r.finished_at,
            ai_usage: AiUsage::from_stored(r.ai_usage),
        })
    }
}

/// Write a job's mutable state (shared by the unit of work and the queue).
pub(super) async fn update_job(conn: &mut sqlx::PgConnection, j: &Job) -> AppResult<()> {
    sqlx::query(
        "UPDATE jobs SET status = $2, attempt = $3, claimed_by = $4, lease_expires_at = $5, error = $6, \
         finished_at = $7, result = $8, ai_usage = $9 WHERE id = $1",
    )
    .bind(j.id)
    .bind(j.status.as_str())
    .bind(j.attempt)
    .bind(&j.claimed_by)
    .bind(j.lease_expires_at)
    .bind(&j.error)
    .bind(j.finished_at)
    .bind(&j.result)
    .bind(j.ai_usage.and_then(|u| serde_json::to_value(u).ok()))
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

#[async_trait]
impl JobRepository for PgUnitOfWork {
    async fn insert(&mut self, j: &Job) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO jobs (id, account_id, workspace_id, kind, status, owner, run_as, payload, attempt, max_attempts, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(j.id)
        .bind(self.tenant.account_id)
        .bind(j.workspace_id)
        .bind(j.kind.as_str())
        .bind(j.status.as_str())
        .bind(&j.owner)
        .bind(&j.run_as)
        .bind(&j.payload)
        .bind(j.attempt)
        .bind(j.max_attempts)
        .bind(j.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Job>> {
        let sql = format!("SELECT {JOB_COLS} FROM jobs WHERE id = $1");
        let row: Option<JobRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(Job::try_from).transpose()
    }

    async fn list(&mut self, workspace: Uuid, q: &JobQuery) -> AppResult<Vec<Job>> {
        // Row-level security already confines rows to the tenant's workspace;
        // the explicit filter keeps the query honest without it.
        let sql = format!(
            "SELECT {JOB_COLS} FROM jobs WHERE workspace_id = $1 \
             AND ($2::text IS NULL OR status = $2) \
             AND ($3::timestamptz IS NULL OR (created_at, id) < ($3::timestamptz, $4::uuid)) \
             ORDER BY created_at DESC, id DESC LIMIT $5"
        );
        let rows: Vec<JobRow> = sqlx::query_as(&sql)
            .bind(workspace)
            .bind(q.status.map(JobStatus::as_str))
            .bind(q.after.map(|k| k.created_at))
            .bind(q.after.map(|k| k.id))
            .bind(i64::try_from(q.limit).unwrap_or(i64::MAX))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(Job::try_from).collect()
    }

    async fn update(&mut self, j: &Job) -> AppResult<()> {
        update_job(&mut self.tx, j).await
    }

    async fn acl(&mut self, job: Uuid) -> AppResult<Vec<(String, AclLevel)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, level FROM job_acl WHERE job_id = $1 ORDER BY principal, level",
        )
        .bind(job)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(p, l)| Ok((p, AclLevel::parse(&l)?)))
            .collect()
    }

    async fn acl_add(
        &mut self,
        job: Uuid,
        principal: &str,
        level: AclLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO job_acl (account_id, workspace_id, job_id, principal, level, subject) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(job)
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
        job: Uuid,
        principal: &str,
        level: AclLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM job_acl WHERE job_id = $1 AND principal = $2 AND level = $3 RETURNING subject",
        )
        .bind(job)
        .bind(principal)
        .bind(level.name())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(subject,)| StoredSubject(subject)))
    }
}
