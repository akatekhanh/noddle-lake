//! In-memory computes: the repository of the unit of work and the fleet.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Mem, MemUow};
use crate::domain::JobStatus;
use crate::domain::compute::lifecycle::{FleetEntry, Transition};
use crate::domain::compute::{
    Compute, ComputeKind, ComputeLevel, ComputeState, Engine, HealthSample, RunMode, StateEvent,
};
use crate::ports::{ComputeCredential, ComputeFleet, ComputeRepository, JobCounts, JobPlacement};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::StoredSubject;

/// What the fakes keep of computes besides the records.
#[derive(Clone, Default)]
pub struct Computes {
    pub computes: Vec<Compute>,
    /// (compute, principal, level, stored subject)
    pub acl: Vec<(Uuid, String, ComputeLevel, String)>,
    /// (job, compute)
    pub jobs: Vec<(Uuid, Uuid)>,
    /// (compute, event)
    pub events: Vec<(Uuid, StateEvent)>,
    /// (compute, secret hash)
    pub secrets: Vec<(Uuid, String)>,
}

fn counts(mem: &Mem, compute: Uuid) -> JobCounts {
    let mut n = JobCounts::default();
    for (job, c) in &mem.compute.jobs {
        if *c != compute {
            continue;
        }
        match mem.jobs.iter().find(|j| j.id == *job) {
            Some(j) if j.status == JobStatus::Running => n.running += 1,
            Some(j) if j.status == JobStatus::Pending && j.attempt < j.max_attempts => {
                n.queued += 1;
            }
            _ => {}
        }
    }
    n
}

fn move_state(mem: &mut Mem, id: Uuid, from: &[ComputeState], to: ComputeState, msg: &str) -> bool {
    let Some(c) = mem.compute.computes.iter_mut().find(|c| c.id == id) else {
        return false;
    };
    if !from.contains(&c.state) {
        return false;
    }
    c.state = to;
    c.state_message = Some(msg.to_string());
    let event = StateEvent {
        at: Utc::now(),
        state: to,
        message: Some(msg.to_string()),
    };
    mem.compute.events.push((id, event));
    true
}

#[async_trait]
impl ComputeRepository for MemUow {
    async fn insert(&mut self, c: &Compute) -> AppResult<()> {
        let all = &mut self.work.compute.computes;
        if all
            .iter()
            .any(|x| x.workspace_id == c.workspace_id && x.name == c.name)
        {
            return Err(AppError::AlreadyExists("ALREADY_EXISTS: compute".into()));
        }
        all.push(c.clone());
        Ok(())
    }
    async fn insert_default(&mut self, c: &Compute) -> AppResult<bool> {
        let all = &mut self.work.compute.computes;
        if all
            .iter()
            .any(|x| x.workspace_id == c.workspace_id && x.is_default)
        {
            return Ok(false);
        }
        all.push(c.clone());
        Ok(true)
    }
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Compute>> {
        let ws = self.tenant.workspace_id;
        let all = &self.work.compute.computes;
        Ok(all
            .iter()
            .find(|c| c.id == id && c.workspace_id == ws)
            .cloned())
    }
    async fn default_compute(&mut self) -> AppResult<Option<Compute>> {
        let ws = self.tenant.workspace_id;
        let all = &self.work.compute.computes;
        Ok(all
            .iter()
            .find(|c| c.is_default && c.workspace_id == ws)
            .cloned())
    }
    async fn list(
        &mut self,
        engine: Option<Engine>,
        kind: Option<ComputeKind>,
    ) -> AppResult<Vec<Compute>> {
        let ws = self.tenant.workspace_id;
        let mut out: Vec<Compute> = (self.work.compute.computes.iter())
            .filter(|c| c.workspace_id == ws)
            .filter(|c| engine.is_none_or(|e| c.engine == e))
            .filter(|c| kind.is_none_or(|k| c.kind == k))
            .cloned()
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }
    async fn update(&mut self, c: &Compute) -> AppResult<()> {
        if let Some(x) = self.work.compute.computes.iter_mut().find(|x| x.id == c.id) {
            *x = c.clone();
        }
        Ok(())
    }
    async fn delete(&mut self, id: Uuid) -> AppResult<bool> {
        let all = &mut self.work.compute.computes;
        let before = all.len();
        all.retain(|c| c.id != id);
        self.work.compute.acl.retain(|(c, ..)| *c != id);
        Ok(all.len() != before)
    }
    async fn set_state(
        &mut self,
        id: Uuid,
        from: &[ComputeState],
        to: ComputeState,
        message: &str,
    ) -> AppResult<bool> {
        Ok(move_state(&mut self.work, id, from, to, message))
    }
    async fn set_secret(&mut self, id: Uuid, secret_hash: &str) -> AppResult<()> {
        let secrets = &mut self.work.compute.secrets;
        secrets.retain(|(c, _)| *c != id);
        secrets.push((id, secret_hash.to_string()));
        Ok(())
    }
    async fn job_counts(&mut self, ids: &[Uuid]) -> AppResult<Vec<JobCounts>> {
        Ok(ids.iter().map(|id| counts(&self.work, *id)).collect())
    }
    async fn assign_job(&mut self, job: Uuid, compute: Uuid) -> AppResult<()> {
        let jobs = &mut self.work.compute.jobs;
        jobs.retain(|(j, _)| *j != job);
        jobs.push((job, compute));
        Ok(())
    }
    async fn failures(&mut self, _compute: Uuid, _since: DateTime<Utc>) -> AppResult<i64> {
        Ok(0)
    }
    async fn timeline(
        &mut self,
        compute: Uuid,
        since: DateTime<Utc>,
    ) -> AppResult<Vec<StateEvent>> {
        let events = &self.work.compute.events;
        Ok(events
            .iter()
            .filter(|(c, e)| *c == compute && e.at >= since)
            .map(|(_, e)| e.clone())
            .collect())
    }
    async fn samples(
        &mut self,
        _compute: Uuid,
        _since: DateTime<Utc>,
    ) -> AppResult<Vec<HealthSample>> {
        Ok(vec![])
    }
    async fn acl(&mut self, compute: Uuid) -> AppResult<Vec<(String, ComputeLevel)>> {
        let mut rows: Vec<(String, ComputeLevel)> = (self.work.compute.acl.iter())
            .filter(|(c, ..)| *c == compute)
            .map(|(_, p, l, _)| (p.clone(), *l))
            .collect();
        rows.sort();
        Ok(rows)
    }
    async fn acl_add(
        &mut self,
        compute: Uuid,
        principal: &str,
        level: ComputeLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let acl = &mut self.work.compute.acl;
        if acl
            .iter()
            .any(|(c, p, l, _)| *c == compute && p == principal && *l == level)
        {
            return Ok(false);
        }
        acl.push((compute, principal.into(), level, subject.into()));
        Ok(true)
    }
    async fn acl_remove(
        &mut self,
        compute: Uuid,
        principal: &str,
        level: ComputeLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let acl = &mut self.work.compute.acl;
        let at = acl
            .iter()
            .position(|(c, p, l, _)| *c == compute && p == principal && *l == level);
        Ok(at.map(|i| StoredSubject(Some(acl.remove(i).3))))
    }
}

/// The fleet over the same memory (every tenant).
pub struct MemFleet(pub Arc<Mutex<Mem>>);

impl MemFleet {
    fn mem(&self) -> std::sync::MutexGuard<'_, Mem> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[async_trait]
impl ComputeFleet for MemFleet {
    async fn configured_workers(&self, _account: Uuid, except: Option<Uuid>) -> AppResult<i64> {
        let mem = self.mem();
        Ok((mem.compute.computes.iter())
            .filter(|c| c.run_mode == RunMode::Managed && Some(c.id) != except)
            .filter(|c| {
                !c.is_default && !matches!(c.state, ComputeState::Stopped | ComputeState::Error)
            })
            .map(|c| i64::from(c.max_workers))
            .sum())
    }
    async fn active(&self) -> AppResult<Vec<FleetEntry>> {
        let mem = self.mem();
        Ok((mem.compute.computes.iter())
            .filter(|c| c.state != ComputeState::Stopped)
            .map(|c| {
                let n = counts(&mem, c.id);
                FleetEntry {
                    id: c.id,
                    account_id: lake_kernel::domain::Tenant::dev().account_id,
                    workspace_id: c.workspace_id,
                    engine: c.engine,
                    run_mode: c.run_mode,
                    state: c.state,
                    auto_stop_minutes: c.auto_stop_minutes,
                    running: n.running,
                    pending: n.queued,
                    idle_since: c.created_at,
                    last_heartbeat_at: c.last_heartbeat_at,
                }
            })
            .collect())
    }
    async fn transition(&self, entry: &FleetEntry, t: &Transition) -> AppResult<bool> {
        let mut mem = self.mem();
        Ok(move_state(
            &mut mem,
            entry.id,
            &[entry.state],
            t.to,
            &t.message,
        ))
    }
    async fn sample(&self, _entries: &[FleetEntry], _at: DateTime<Utc>) -> AppResult<()> {
        Ok(())
    }
    async fn credential(&self, client_id: Uuid) -> AppResult<Option<ComputeCredential>> {
        let mem = self.mem();
        let Some(c) = (mem.compute.computes.iter()).find(|c| c.client_id == Some(client_id)) else {
            return Ok(None);
        };
        let secret = mem.compute.secrets.iter().find(|(id, _)| *id == c.id);
        Ok(Some(ComputeCredential {
            compute_id: c.id,
            account_id: lake_kernel::domain::Tenant::dev().account_id,
            workspace_id: c.workspace_id,
            principal: c.principal.clone().unwrap_or_default(),
            engine: c.engine,
            secret_hash: secret.map(|(_, h)| h.clone()),
        }))
    }
    async fn seen(&self, compute: Uuid, at: DateTime<Utc>) -> AppResult<()> {
        let mut mem = self.mem();
        if let Some(c) = mem.compute.computes.iter_mut().find(|c| c.id == compute) {
            c.last_heartbeat_at = Some(at);
            c.state = ComputeState::Running;
        }
        Ok(())
    }
    async fn placements(&self, jobs: &[Uuid]) -> AppResult<Vec<JobPlacement>> {
        let mem = self.mem();
        Ok((mem.compute.jobs.iter())
            .filter(|(j, _)| jobs.contains(j))
            .filter_map(|(j, c)| {
                let compute = mem.compute.computes.iter().find(|x| x.id == *c)?;
                Some(JobPlacement {
                    job_id: *j,
                    compute_id: *c,
                    engine: compute.engine,
                })
            })
            .collect())
    }
}
