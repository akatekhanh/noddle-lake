//! The scheduler side of the agent stream (contracts/agent.proto): offers,
//! claims, lease renewal, completion and the lease sweeper (business-spec
//! state_machine). In phase 2 the scheduler component runs inside the
//! metastore process, because jobs are rows of the metastore database.
//!
//! Agents are identified by their client certificate (the adapter passes the
//! CN); every transition checks that the agent holds the job's lease.

mod history;

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::Core;
use super::oltp::claims::{self, InternalSpec, Rebuilt};
pub use super::oltp::claims::{ChangeFeedSpec, OltpProvisionSpec, ServeCopySpec, SyncTableSpec};
pub use super::system::SystemExportSpec;
use crate::domain::compute::{ComputeSpec, lifecycle};
use crate::domain::job_ai::AiUsage;
use crate::domain::{ExportRange, Job, JobKind, JobStatus, JobTokenClaims};
use crate::ports::{Completion, JobPlacement, LockWait, Placement, ServedSnapshot};
pub use history::{JobPlace, job_entry};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;

/// Answer to Hello.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    pub agent_id: String,
    pub heartbeat_secs: u32,
    pub lease_secs: u32,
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
    pub system_export: Option<SystemExportSpec>,
    /// The compute the job runs on and its limits (None: queued before phase 6).
    pub compute: Option<ComputeSpec>,
    /// Phase 10: a vector_sync job's index rebuild (agent.proto VectorSyncSpec).
    pub vector_sync: Option<super::ai::sync::VectorSyncSpec>,
    /// ADR-031: a stream_ingest job's broker read (agent.proto StreamIngestSpec).
    pub stream_ingest: Option<super::stream::StreamIngestSpec>,
    /// ADR-039: a workspace_purge job's work (agent.proto WorkspacePurge).
    pub workspace_purge: Option<crate::ports::purge::WorkspacePurge>,
    /// Phase 14: a sql job's AI gateway access (agent.proto AiAccess).
    pub ai: Option<super::ai::job_access::JobAiAccess>,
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

/// What a completed job changes: the mart a serve_copy job now serves (the
/// job's own mart and pinned snapshot), a system table's export cursor (the
/// end of the job's range), or an OLTP record (`oltp::claims::completion`).
fn completion(job: &Job) -> Option<Completion> {
    if job.kind == JobKind::SystemExport {
        let range = ExportRange::from_payload(&job.payload).ok()?;
        return Some(Completion::SystemExported {
            job_id: job.id,
            table: range.table.name,
            to_cursor: range.to,
        });
    }
    if job.kind != JobKind::ServeCopy {
        return claims::completion(job);
    }
    let mart_id = Uuid::parse_str(job.payload.get("mart_id")?.as_str()?).ok()?;
    Some(Completion::Served(ServedSnapshot {
        mart_id,
        snapshot_id: job.payload.get("snapshot_id")?.as_i64()?,
    }))
}

/// Kinds whose spec is rebuilt at claim time: the internal kinds from their
/// record, stream_ingest from its connection (ADR-031).
fn rebuilt_at_claim(kind: JobKind) -> bool {
    kind.is_internal() || kind == JobKind::StreamIngest
}

/// Whether a job placed at `place` may be claimed by an agent of `plane`:
/// a job of a trial, active or closing account on that plane (openapi
/// Account.status). A closing account's pending jobs were cancelled when its
/// purge froze it, so what runs then is what the purge queued - OLTP drops
/// and workspace_purge (ADR-039). A suspended or deleted account's jobs never
/// run (AC-TEN-03).
fn admitted(place: &Placement, _kind: JobKind, plane: Uuid) -> bool {
    (place.account_active || place.account_closing) && place.data_plane_id == Some(plane)
}

/// Job ids as the agent sends them; anything that is not a UUID is ignored.
pub fn parse_ids(raw: &[String]) -> Vec<Uuid> {
    raw.iter().filter_map(|r| Uuid::parse_str(r).ok()).collect()
}

impl SchedulerService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        SchedulerService { core }
    }

    /// The services' core, for tests of code built on it.
    #[cfg(test)]
    pub(crate) fn core(&self) -> Arc<Core> {
        self.core.clone()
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

    /// Pending jobs this agent can run, at most `slots` of them: jobs of
    /// active accounts whose workspace runs on the agent's data plane
    /// (`plane`, from its admission; R-11). Offers are hints.
    pub async fn offers(
        &self,
        plane: Uuid,
        kinds: &[JobKind],
        slots: usize,
    ) -> AppResult<Vec<(Uuid, JobKind)>> {
        if kinds.is_empty() || slots == 0 {
            return Ok(vec![]);
        }
        self.core.deps.queue.pending(plane, kinds, slots).await
    }

    /// The compute of each offered job that has one (JobOffer.compute_id, engine).
    pub async fn placements(&self, jobs: &[Uuid]) -> AppResult<Vec<JobPlacement>> {
        if jobs.is_empty() {
            return Ok(vec![]);
        }
        self.core.deps.compute.placements(jobs).await
    }

    /// pending -> running under a row lock; a competing claim is refused,
    /// and so is a job of another data plane or of a suspended account
    /// (its attempt count stays as it was, AC-TEN-03).
    pub async fn claim(&self, agent: &str, plane: Uuid, job_id: &str) -> AppResult<Claim> {
        let Ok(id) = Uuid::parse_str(job_id) else {
            return Ok(Claim::refused());
        };
        let Some(place) = self.core.deps.queue.placement(id).await? else {
            return Ok(Claim::refused());
        };
        let Some((mut job, mut lock)) = self.core.deps.queue.lock(id, LockWait::Skip).await? else {
            return Ok(Claim::refused());
        };
        let now = self.core.now();
        if !admitted(&place, job.kind, plane)
            || !JobKind::AGENT_KINDS.contains(&job.kind)
            || job.claim(agent, now + self.lease()).is_err()
        {
            return Ok(Claim::refused());
        }
        // At most max_workers jobs of a running compute (business-spec compute.rules).
        let compute = match lock.compute().await? {
            Some(a) => match lifecycle::admit(&a) {
                Ok(spec) => Some(spec),
                Err(_) => return Ok(Claim::refused()),
            },
            None => None,
        };
        let internal = if rebuilt_at_claim(job.kind) {
            let rebuilt = if job.kind == JobKind::StreamIngest {
                super::stream::rebuild(&self.core, &job, place.account_id).await?
            } else if job.kind == JobKind::WorkspacePurge {
                super::platform::purge_planes::claim_spec(&job, place.account_id)
            } else {
                claims::rebuild(&self.core, &job, place.account_id).await?
            };
            match rebuilt {
                Rebuilt::Granted(spec) => *spec,
                Rebuilt::Refused(why) => {
                    // Final: retrying cannot bring the record or the permission back.
                    job.fail(&why, now)?;
                    lock.save(&job, None).await?;
                    return Ok(Claim::refused());
                }
            }
        } else {
            InternalSpec::default()
        };
        let mut spec = self.spec(&job, place.account_id, now, internal)?;
        spec.compute = compute;
        spec.ai = self.ai_access(&job, &spec.sql, place.account_id).await;
        // The counts are the attempt's own (openapi Job.ai_usage).
        job.ai_usage = None;
        lock.save(&job, None).await?;
        Ok(Claim {
            granted: true,
            attempt: job.attempt,
            lease_expires_at: job.lease_expires_at,
            spec: Some(spec),
        })
    }

    /// The spec a granted claim hands the agent. Only a user kind (sql)
    /// reads its statement from the payload; an internal kind's spec was
    /// rebuilt from its record (`claims::rebuild`).
    fn spec(
        &self,
        job: &Job,
        account: Uuid,
        now: DateTime<Utc>,
        internal: InternalSpec,
    ) -> AppResult<JobSpec> {
        let ttl = Duration::seconds(self.core.deps.settings.job_token_ttl_secs.max(60));
        let tenant = Tenant {
            account_id: account,
            workspace_id: job.workspace_id,
        };
        let claims = JobTokenClaims::new(&job.run_as, tenant, job.id, (now + ttl).timestamp());
        let token = self.core.deps.tokens.sign_job(&claims)?;
        let (catalog, sql) = if rebuilt_at_claim(job.kind) {
            (internal.catalog, internal.evaluation.unwrap_or_default())
        } else {
            (text(&job.payload, "catalog"), text(&job.payload, "sql"))
        };
        Ok(JobSpec {
            kind: job.kind,
            run_as: job.run_as.clone(),
            workspace_id: job.workspace_id,
            catalog,
            sql,
            serve_copy: internal.serve_copy,
            catalog_token: format!("job:{token}"),
            sync_table: internal.sync_table,
            change_feed: internal.change_feed,
            oltp_provision: internal.oltp_provision,
            system_export: internal.system_export,
            compute: None,
            vector_sync: internal.vector_sync,
            stream_ingest: internal.stream_ingest,
            workspace_purge: internal.workspace_purge,
            ai: None,
        })
    }

    /// A sql job's AI access when its statement may call AI functions
    /// (P14c). One that cannot be minted is logged and left out: the job
    /// still runs and its AI functions fail with FAILED_PRECONDITION.
    async fn ai_access(
        &self,
        job: &Job,
        sql: &str,
        account: Uuid,
    ) -> Option<super::ai::job_access::JobAiAccess> {
        if !super::ai::job_access::wants_ai(job, sql) {
            return None;
        }
        match super::ai::job_access::for_job(&self.core, job, account).await {
            Ok(access) => access,
            Err(e) => {
                tracing::warn!(job = %job.id, error = %e, "no AI access for the job");
                None
            }
        }
    }

    /// Keep a running job's AI function counts (agent.proto
    /// JobProgress.ai); false when `agent` no longer holds that attempt.
    pub async fn ai_progress(
        &self,
        agent: &str,
        job_id: &str,
        attempt: u32,
        usage: AiUsage,
    ) -> AppResult<bool> {
        let Ok(id) = Uuid::parse_str(job_id) else {
            return Ok(false);
        };
        self.core
            .deps
            .queue
            .record_ai_usage(agent, id, attempt, usage)
            .await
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
    /// Returns false when the agent no longer holds the job or `attempt` is
    /// not the job's current one (stale result; 0 = an agent older than the
    /// field, accepted while it holds the lease).
    pub async fn complete(
        &self,
        agent: &str,
        job_id: &str,
        attempt: u32,
        result_json: &str,
    ) -> AppResult<bool> {
        let result = serde_json::from_str::<Value>(result_json).ok();
        // A sql job's final AI counts ride in its summary (agent.proto CompleteJob).
        let ai = result.as_ref().and_then(AiUsage::from_summary);
        self.transition(agent, job_id, attempt, |job, now| {
            job.result = result.clone();
            if ai.is_some() {
                job.ai_usage = ai;
            }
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
        attempt: u32,
        (error, retryable): (&str, bool),
    ) -> AppResult<bool> {
        self.transition(agent, job_id, attempt, |job, now| {
            job.fail_or_retry(error, retryable, now).is_ok()
        })
        .await
    }

    async fn transition(
        &self,
        agent: &str,
        job_id: &str,
        attempt: u32,
        change: impl Fn(&mut Job, DateTime<Utc>) -> bool + Send,
    ) -> AppResult<bool> {
        let Ok(id) = Uuid::parse_str(job_id) else {
            return Ok(false);
        };
        // Wait for the row: a heartbeat may hold it for a moment.
        let Some((mut job, lock)) = self.core.deps.queue.lock(id, LockWait::Wait).await? else {
            return Ok(false);
        };
        let current = attempt == 0 || i64::from(attempt) == i64::from(job.attempt);
        if !current || !job.held_by(agent) || !change(&mut job, self.core.now()) {
            return Ok(false);
        }
        let effect = match job.status {
            JobStatus::Succeeded => completion(&job),
            _ => None,
        };
        lock.save(&job, effect).await?;
        if job.status.is_terminal() {
            // A workflow task may be waiting on this job.
            self.core.wake_workflows();
            self.record_statement(&job).await;
        }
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
                if job.status.is_terminal() {
                    self.core.wake_workflows();
                    self.record_statement(&job).await;
                }
            }
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_of_trial_active_and_closing_accounts_are_admitted() {
        let plane = Uuid::from_u128(1);
        let place = |active, closing| Placement {
            account_id: Uuid::from_u128(2),
            account_active: active,
            account_closing: closing,
            data_plane_id: Some(plane),
        };
        assert!(admitted(&place(true, false), JobKind::Sql, plane));
        assert!(admitted(
            &place(true, false),
            JobKind::WorkspacePurge,
            plane
        ));
        let closing = place(false, true);
        for kind in JobKind::AGENT_KINDS {
            assert!(admitted(&closing, kind, plane), "{}", kind.as_str());
        }
        let suspended = place(false, false);
        assert!(!admitted(&suspended, JobKind::WorkspacePurge, plane));
        let other_plane = Uuid::from_u128(3);
        assert!(!admitted(&closing, JobKind::WorkspacePurge, other_plane));
    }
}
