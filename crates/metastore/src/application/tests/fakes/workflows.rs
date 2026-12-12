//! In-memory workflows: definitions, ACL rows, schedules and runs, the
//! scheduler's cross-tenant view of them, and a UTC-only timezone database.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Mem, MemUow};
use crate::domain::AclLevel;
use crate::domain::workflow::{
    RunState, Schedule, TriggerKind, UtcZone, Workflow, WorkflowKey, WorkflowRun, ZoneRules,
};
use crate::ports::workflows::{
    RunQuery, TimeZones, WorkItem, WorkflowRepository, WorkflowSchedule,
};
use lake_kernel::application::AppResult;
use lake_kernel::domain::{DomainError, Tenant};
use lake_kernel::ports::StoredSubject;

#[derive(Clone, Default)]
pub struct Workflows {
    pub defs: Vec<Workflow>,
    /// (workflow, principal, level, stored subject)
    pub acl: Vec<(Uuid, String, AclLevel, String)>,
    pub schedules: Vec<Schedule>,
    pub runs: Vec<WorkflowRun>,
}

fn active(r: &WorkflowRun) -> bool {
    matches!(r.state, RunState::Queued | RunState::Running)
}

impl MemUow {
    fn ws(&self) -> Uuid {
        self.tenant.workspace_id
    }
}

#[async_trait]
impl WorkflowRepository for MemUow {
    async fn insert(&mut self, w: &Workflow) -> AppResult<()> {
        self.work.workflows.defs.push(w.clone());
        Ok(())
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Workflow>> {
        let ws = self.ws();
        Ok(self
            .work
            .workflows
            .defs
            .iter()
            .find(|w| w.id == id && w.workspace_id == ws)
            .cloned())
    }

    async fn lock(&mut self, id: Uuid) -> AppResult<Option<Workflow>> {
        self.get(id).await
    }

    async fn list(
        &mut self,
        after: Option<&WorkflowKey>,
        limit: usize,
    ) -> AppResult<Vec<Workflow>> {
        let ws = self.ws();
        let mut rows: Vec<Workflow> = self
            .work
            .workflows
            .defs
            .iter()
            .filter(|w| w.workspace_id == ws)
            .filter(|w| {
                after.is_none_or(|k| (w.settings.name.as_str(), w.id) > (k.name.as_str(), k.id))
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| (&a.settings.name, a.id).cmp(&(&b.settings.name, b.id)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn update(&mut self, w: &Workflow) -> AppResult<()> {
        if let Some(row) = self.work.workflows.defs.iter_mut().find(|r| r.id == w.id) {
            *row = w.clone();
        }
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        let wf = &mut self.work.workflows;
        wf.defs.retain(|w| w.id != id);
        wf.acl.retain(|a| a.0 != id);
        wf.schedules.retain(|s| s.workflow_id != id);
        wf.runs.retain(|r| r.workflow_id != id);
        Ok(())
    }

    async fn acl(&mut self, id: Uuid) -> AppResult<Vec<(String, AclLevel)>> {
        let mut rows: Vec<(String, AclLevel)> = self
            .work
            .workflows
            .acl
            .iter()
            .filter(|a| a.0 == id)
            .map(|a| (a.1.clone(), a.2))
            .collect();
        rows.sort_by(|a, b| (&a.0, a.1.name()).cmp(&(&b.0, b.1.name())));
        Ok(rows)
    }

    async fn acl_add(
        &mut self,
        id: Uuid,
        principal: &str,
        level: AclLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let acl = &mut self.work.workflows.acl;
        if acl
            .iter()
            .any(|a| a.0 == id && a.1 == principal && a.2 == level)
        {
            return Ok(false);
        }
        acl.push((id, principal.to_string(), level, subject.to_string()));
        Ok(true)
    }

    async fn acl_remove(
        &mut self,
        id: Uuid,
        principal: &str,
        level: AclLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let acl = &mut self.work.workflows.acl;
        let Some(pos) = acl
            .iter()
            .position(|a| a.0 == id && a.1 == principal && a.2 == level)
        else {
            return Ok(None);
        };
        Ok(Some(StoredSubject(Some(acl.remove(pos).3))))
    }

    async fn schedule(&mut self, id: Uuid) -> AppResult<Option<Schedule>> {
        Ok(self
            .work
            .workflows
            .schedules
            .iter()
            .find(|s| s.workflow_id == id)
            .cloned())
    }

    async fn lock_schedule(&mut self, id: Uuid) -> AppResult<Option<Schedule>> {
        self.schedule(id).await
    }

    async fn save_schedule(&mut self, s: &Schedule) -> AppResult<()> {
        let all = &mut self.work.workflows.schedules;
        all.retain(|r| r.workflow_id != s.workflow_id);
        all.push(s.clone());
        Ok(())
    }

    async fn delete_schedule(&mut self, id: Uuid) -> AppResult<()> {
        self.work
            .workflows
            .schedules
            .retain(|s| s.workflow_id != id);
        Ok(())
    }

    async fn insert_run(&mut self, r: &WorkflowRun) -> AppResult<()> {
        self.work.workflows.runs.push(r.clone());
        Ok(())
    }

    async fn run(&mut self, id: Uuid) -> AppResult<Option<WorkflowRun>> {
        let ws = self.ws();
        Ok(self
            .work
            .workflows
            .runs
            .iter()
            .find(|r| r.id == id && r.workspace_id == ws)
            .cloned())
    }

    async fn lock_run(&mut self, id: Uuid, _skip_locked: bool) -> AppResult<Option<WorkflowRun>> {
        self.run(id).await
    }

    async fn save_run(&mut self, r: &WorkflowRun) -> AppResult<()> {
        if let Some(row) = self.work.workflows.runs.iter_mut().find(|x| x.id == r.id) {
            *row = r.clone();
        }
        Ok(())
    }

    async fn runs(&mut self, workflow: Uuid, q: &RunQuery) -> AppResult<Vec<WorkflowRun>> {
        let mut rows: Vec<WorkflowRun> = self
            .work
            .workflows
            .runs
            .iter()
            .filter(|r| r.workflow_id == workflow)
            .filter(|r| q.state.is_none_or(|s| r.state == s))
            .filter(|r| {
                q.after
                    .is_none_or(|k| (r.created_at, r.id) < (k.created_at, k.id))
            })
            .cloned()
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse((r.created_at, r.id)));
        rows.truncate(q.limit);
        Ok(rows)
    }

    async fn last_runs(&mut self, workflows: &[Uuid]) -> AppResult<Vec<WorkflowRun>> {
        let mut out = Vec::new();
        for id in workflows {
            let q = RunQuery {
                limit: 1,
                ..RunQuery::default()
            };
            out.extend(self.runs(*id, &q).await?);
        }
        Ok(out)
    }

    async fn active_runs(&mut self, workflow: Uuid) -> AppResult<Vec<Uuid>> {
        Ok(self
            .work
            .workflows
            .runs
            .iter()
            .filter(|r| r.workflow_id == workflow && active(r))
            .map(|r| r.id)
            .collect())
    }
}

/// The scheduler's view over the shared state (the fakes have one account).
pub struct MemWorkflowSchedule(pub Arc<Mutex<Mem>>);

fn tenant_of(ws: Uuid) -> Tenant {
    Tenant {
        account_id: Tenant::dev().account_id,
        workspace_id: ws,
    }
}

#[async_trait]
impl WorkflowSchedule for MemWorkflowSchedule {
    async fn due(&self, now: DateTime<Utc>, limit: usize) -> AppResult<Vec<WorkItem>> {
        let mem = self.0.lock().unwrap();
        let wf = &mem.workflows;
        Ok(wf
            .schedules
            .iter()
            .filter(|s| s.kind == TriggerKind::TableUpdate || s.cron_due(now))
            .filter_map(|s| wf.defs.iter().find(|w| w.id == s.workflow_id && !w.paused))
            .map(|w| WorkItem {
                tenant: tenant_of(w.workspace_id),
                workflow_id: w.id,
                run_id: None,
            })
            .take(limit)
            .collect())
    }

    async fn active_runs(&self, limit: usize) -> AppResult<Vec<WorkItem>> {
        let mem = self.0.lock().unwrap();
        Ok(mem
            .workflows
            .runs
            .iter()
            .filter(|r| active(r))
            .map(|r| WorkItem {
                tenant: tenant_of(r.workspace_id),
                workflow_id: r.workflow_id,
                run_id: Some(r.id),
            })
            .take(limit)
            .collect())
    }

    async fn run_of_job(&self, job: Uuid) -> AppResult<Option<WorkItem>> {
        let mem = self.0.lock().unwrap();
        Ok(mem
            .workflows
            .runs
            .iter()
            .find(|r| r.tasks.iter().any(|t| t.job_id == Some(job)))
            .map(|r| WorkItem {
                tenant: tenant_of(r.workspace_id),
                workflow_id: r.workflow_id,
                run_id: Some(r.id),
            }))
    }
}

/// Only "UTC" exists (the jiff adapter has its own tests).
pub struct UtcOnly;

impl TimeZones for UtcOnly {
    fn zone(&self, name: &str) -> Result<Arc<dyn ZoneRules>, DomainError> {
        if name == "UTC" {
            Ok(Arc::new(UtcZone))
        } else {
            Err(DomainError::Invalid(format!("unknown timezone {name:?}")))
        }
    }
}
