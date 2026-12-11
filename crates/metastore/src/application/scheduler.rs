//! The scheduler side of the agent stream (contracts/agent.proto): offers,
//! claims, lease renewal, completion and the lease sweeper (business-spec
//! state_machine). In phase 2 the scheduler component runs inside the
//! metastore process, because jobs are rows of the metastore database.
//!
//! Agents are identified by their client certificate (the adapter passes the
//! CN); every transition checks that the agent holds the job's lease.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::oltp::claims;
pub use super::oltp::claims::{ChangeFeedSpec, OltpProvisionSpec, SyncTableSpec};
use super::{AppResult, Core};
use crate::domain::{Job, JobKind, JobStatus, JobTokenClaims};
use crate::ports::{Completion, LockWait, ServedSnapshot};

/// Answer to Hello.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    pub agent_id: String,
    pub heartbeat_secs: u32,
    pub lease_secs: u32,
}

/// A serve_copy job's pinned copy (ADR-007).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServeCopySpec {
    pub mart_id: String,
    pub source_table: String,
    pub snapshot_id: i64,
    pub target_table: String,
}

/// What a granted claim hands the agent. `catalog_token` is secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobSpec {
    pub kind: JobKind,
    pub run_as: String,
    pub workspace_id: Uuid,
    pub catalog: String,
    pub sql: String,
    pub serve_copy: Option<ServeCopySpec>,
    pub catalog_token: String,
    pub sync_table: Option<SyncTableSpec>,
    pub change_feed: Option<ChangeFeedSpec>,
    pub oltp_provision: Option<OltpProvisionSpec>,
}

/// Outcome of ClaimJob (AC-JOB-01: at most one agent is granted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub granted: bool,
    pub attempt: i32,
    pub lease_expires_at: Option<DateTime<Utc>>,
    pub spec: Option<JobSpec>,
}

impl Claim {
    fn refused() -> Self {
        Claim {
            granted: false,
            attempt: 0,
            lease_expires_at: None,
            spec: None,
        }
    }
}

#[derive(Clone)]
pub struct SchedulerService {
    core: Arc<Core>,
}

fn text(payload: &Value, key: &str) -> String {
    payload
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn serve_copy_spec(job: &Job) -> Option<ServeCopySpec> {
    (job.kind == JobKind::ServeCopy).then(|| ServeCopySpec {
        mart_id: text(&job.payload, "mart_id"),
        source_table: text(&job.payload, "source_table"),
        snapshot_id: job
            .payload
            .get("snapshot_id")
            .and_then(Value::as_i64)
            .unwrap_or(-1),
        target_table: text(&job.payload, "target_table"),
    })
}

/// What a completed job changes: the mart a serve_copy job now serves, or
/// an OLTP record (`oltp::claims::completion`).
fn completion(job: &Job) -> Option<Completion> {
    if job.kind != JobKind::ServeCopy {
        return claims::completion(job);
    }
    let spec = serve_copy_spec(job)?;
    Some(Completion::Served(ServedSnapshot {
        mart_id: Uuid::parse_str(&spec.mart_id).ok()?,
        snapshot_id: spec.snapshot_id,
    }))
}

/// Job ids as the agent sends them; anything that is not a UUID is ignored.
pub fn parse_ids(raw: &[String]) -> Vec<Uuid> {
    raw.iter().filter_map(|r| Uuid::parse_str(r).ok()).collect()
}

impl SchedulerService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        SchedulerService { core }
    }

    fn lease(&self) -> Duration {
        Duration::seconds(self.core.deps.settings.lease_secs.max(1))
    }

    pub fn welcome(&self, agent: &str) -> Welcome {
        let lease = self
            .core
            .deps
            .settings
            .lease_secs
            .clamp(1, i64::from(u32::MAX));
        let lease_secs = u32::try_from(lease).unwrap_or(u32::MAX);
        Welcome {
            agent_id: agent.to_string(),
            heartbeat_secs: (lease_secs / 3).max(1),
            lease_secs,
        }
    }

    /// Pending jobs this agent can run, at most `slots` of them. Offers are hints.
    pub async fn offers(&self, kinds: &[JobKind], slots: usize) -> AppResult<Vec<(Uuid, JobKind)>> {
        if kinds.is_empty() || slots == 0 {
            return Ok(vec![]);
        }
        self.core.deps.queue.pending(kinds, slots).await
    }

    /// pending -> running under a row lock; a competing claim is refused.
    pub async fn claim(&self, agent: &str, job_id: &str) -> AppResult<Claim> {
        let Ok(id) = Uuid::parse_str(job_id) else {
            return Ok(Claim::refused());
        };
        let Some((mut job, lock)) = self.core.deps.queue.lock(id, LockWait::Skip).await? else {
            return Ok(Claim::refused());
        };
        let now = self.core.now();
        if !JobKind::AGENT_KINDS.contains(&job.kind)
            || job.claim(agent, now + self.lease()).is_err()
        {
            return Ok(Claim::refused());
        }
        if let Some(why) = claims::refusal(&self.core, &job).await? {
            // Final: retrying cannot bring the permission back.
            job.fail(&why, now)?;
            lock.save(&job, None).await?;
            return Ok(Claim::refused());
        }
        let spec = self.spec(&job, now)?;
        lock.save(&job, None).await?;
        Ok(Claim {
            granted: true,
            attempt: job.attempt,
            lease_expires_at: job.lease_expires_at,
            spec: Some(spec),
        })
    }

    fn spec(&self, job: &Job, now: DateTime<Utc>) -> AppResult<JobSpec> {
        let ttl = Duration::seconds(self.core.deps.settings.job_token_ttl_secs.max(60));
        let claims = JobTokenClaims {
            sub: job.run_as.clone(),
            acc: crate::domain::Tenant::dev().account_id,
            ws: job.workspace_id,
            job: job.id,
            exp: (now + ttl).timestamp(),
        };
        let token = self.core.deps.tokens.sign_job(&claims)?;
        Ok(JobSpec {
            kind: job.kind,
            run_as: job.run_as.clone(),
            workspace_id: job.workspace_id,
            catalog: text(&job.payload, "catalog"),
            sql: text(&job.payload, "sql"),
            serve_copy: serve_copy_spec(job),
            catalog_token: format!("job:{token}"),
            sync_table: claims::sync_table_spec(job),
            change_feed: claims::change_feed_spec(job),
            oltp_provision: claims::provision_spec(job),
        })
    }

    /// Renew the leases of the listed jobs the agent holds.
    pub async fn heartbeat(
        &self,
        agent: &str,
        running: &[Uuid],
    ) -> AppResult<(Vec<Uuid>, DateTime<Utc>)> {
        let until = self.core.now() + self.lease();
        if running.is_empty() {
            return Ok((vec![], until));
        }
        let renewed = self.core.deps.queue.renew(agent, running, until).await?;
        Ok((renewed, until))
    }

    /// running -> succeeded; a serve_copy job also marks its mart served.
    /// Returns false when the agent no longer holds the job (stale result).
    pub async fn complete(&self, agent: &str, job_id: &str, result_json: &str) -> AppResult<bool> {
        let result = serde_json::from_str::<Value>(result_json).ok();
        self.transition(agent, job_id, |job, now| {
            job.result = result.clone();
            job.complete(now).is_ok()
        })
        .await
    }

    /// running -> failed, or back to pending while attempts remain and the
    /// failure is retryable.
    pub async fn fail(
        &self,
        agent: &str,
        job_id: &str,
        error: &str,
        retryable: bool,
    ) -> AppResult<bool> {
        self.transition(agent, job_id, |job, now| {
            job.fail_or_retry(error, retryable, now).is_ok()
        })
        .await
    }

    async fn transition(
        &self,
        agent: &str,
        job_id: &str,
        change: impl Fn(&mut Job, DateTime<Utc>) -> bool + Send,
    ) -> AppResult<bool> {
        let Ok(id) = Uuid::parse_str(job_id) else {
            return Ok(false);
        };
        // Wait for the row: a heartbeat may hold it for a moment.
        let Some((mut job, lock)) = self.core.deps.queue.lock(id, LockWait::Wait).await? else {
            return Ok(false);
        };
        if !job.held_by(agent) || !change(&mut job, self.core.now()) {
            return Ok(false);
        }
        let effect = match job.status {
            JobStatus::Succeeded => completion(&job),
            _ => None,
        };
        lock.save(&job, effect).await?;
        Ok(true)
    }

    /// Jobs among `ids` that were cancelled; the agent is told to stop them.
    pub async fn cancelled(&self, ids: &[Uuid]) -> AppResult<Vec<Uuid>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let statuses = self.core.deps.queue.statuses(ids).await?;
        Ok(statuses
            .into_iter()
            .filter(|(_, s)| *s == JobStatus::Cancelled)
            .map(|(id, _)| id)
            .collect())
    }

    /// Requeue (or finally fail) every running job whose lease ran out,
    /// keeping its attempt count (AC-JOB-03). Returns how many changed.
    pub async fn sweep(&self) -> AppResult<usize> {
        let now = self.core.now();
        let mut changed = 0;
        for id in self.core.deps.queue.expired(now).await? {
            let Some((mut job, lock)) = self.core.deps.queue.lock(id, LockWait::Skip).await? else {
                continue;
            };
            let expired =
                job.status == JobStatus::Running && job.lease_expires_at.is_some_and(|t| t < now);
            if expired && job.expire_lease(now).is_ok() {
                lock.save(&job, None).await?;
                changed += 1;
            }
        }
        Ok(changed)
    }
}
