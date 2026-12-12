//! Triggers (business-spec workflows rules 3-5): the schedule row of a
//! workflow in the one schedule store, firing due schedules, and starting
//! a run within max_concurrent_runs.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::WorkflowService;
use crate::application::Core;
use crate::domain::workflow::params;
use crate::domain::workflow::schedule::NO_SNAPSHOT;
use crate::domain::workflow::{
    CronSchedule, NewRun, ParentLink, Schedule, TriggerKind, Workflow, WorkflowRun,
};
use crate::ports::UnitOfWork;
use crate::ports::workflows::WorkItem;
use lake_catalog::application::resolve;
use lake_catalog::domain::TableFullName;
use lake_kernel::application::{AppError, AppResult};

/// The next cron slot of `wf`, or None (other trigger, paused, nothing ahead).
pub(super) async fn next_run_at(
    uow: &mut dyn UnitOfWork,
    wf: &Workflow,
) -> AppResult<Option<DateTime<Utc>>> {
    if wf.paused || wf.settings.trigger.kind != TriggerKind::Cron {
        return Ok(None);
    }
    Ok(uow
        .workflows()
        .schedule(wf.id)
        .await?
        .and_then(|s| s.next_fire_at))
}

/// The current snapshot of each watched table (NO_SNAPSHOT when the table
/// has none or does not exist yet).
async fn snapshots(
    uow: &mut dyn UnitOfWork,
    tables: &[String],
) -> AppResult<BTreeMap<String, i64>> {
    let mut seen = BTreeMap::new();
    for name in tables {
        let snapshot = match TableFullName::parse(name) {
            Ok(full) => match resolve::table_by_name(&mut *uow, &full, false).await {
                Ok((_, _, t)) => t
                    .metadata
                    .as_ref()
                    .and_then(|m| m.get("current-snapshot-id"))
                    .and_then(Value::as_i64)
                    .filter(|id| *id >= 0)
                    .unwrap_or(NO_SNAPSHOT),
                Err(AppError::NotFound(..)) => NO_SNAPSHOT,
                Err(e) => return Err(e),
            },
            Err(_) => NO_SNAPSHOT,
        };
        seen.insert(name.clone(), snapshot);
    }
    Ok(seen)
}

fn same_trigger(a: &Workflow, b: &Workflow) -> bool {
    a.settings.trigger == b.settings.trigger
}

/// Write the schedule a workflow's trigger needs (none for manual). An
/// unchanged trigger keeps its row, so slots already missed still fire.
pub(super) async fn arm(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    wf: &Workflow,
    previous: Option<&Workflow>,
) -> AppResult<()> {
    if previous.is_some_and(|p| same_trigger(p, wf))
        && uow.workflows().schedule(wf.id).await?.is_some()
    {
        return Ok(());
    }
    let trigger = &wf.settings.trigger;
    let schedule = match trigger.kind {
        TriggerKind::Manual => return uow.workflows().delete_schedule(wf.id).await,
        TriggerKind::Cron => {
            let cron = CronSchedule::parse(trigger.cron.as_deref().unwrap_or_default())?;
            let zone = core.deps.zones.zone(&trigger.timezone)?;
            Schedule::cron(wf.id, cron.next_after(core.now(), zone.as_ref()))
        }
        TriggerKind::TableUpdate => Schedule::tables(wf.id, snapshots(uow, &trigger.tables).await?),
    };
    uow.workflows().save_schedule(&schedule).await
}

/// Record a new run of `wf` (whose row the caller has locked, so the count
/// of active runs holds): queued, or skipped past max_concurrent_runs.
pub(super) async fn new_run(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    wf: &Workflow,
    start: (TriggerKind, BTreeMap<String, String>),
    parent: Option<(ParentLink, i32)>,
) -> AppResult<WorkflowRun> {
    let active = uow.workflows().active_runs(wf.id).await?.len();
    let (trigger, parameters) = start;
    let (parent, depth) = match parent {
        Some((link, depth)) => (Some(link), depth),
        None => (None, 0),
    };
    let new = NewRun {
        id: core.new_id(),
        workflow_id: wf.id,
        workspace_id: wf.workspace_id,
        trigger,
        parameters,
        run_as: wf.run_as.clone(),
        owner: wf.owner.clone(),
        settings: wf.settings.clone(),
        parent,
        depth,
    };
    let run = WorkflowRun::new(new, active, core.now());
    uow.workflows().insert_run(&run).await?;
    Ok(run)
}

/// Whether the locked schedule fires now; updates it either way.
async fn due(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    wf: &Workflow,
    schedule: &mut Schedule,
) -> AppResult<bool> {
    let now = core.now();
    let trigger = &wf.settings.trigger;
    match schedule.kind {
        TriggerKind::Cron if schedule.cron_due(now) => {
            let cron = CronSchedule::parse(trigger.cron.as_deref().unwrap_or_default())?;
            let zone = core.deps.zones.zone(&trigger.timezone)?;
            schedule.fired(now, cron.next_after(now, zone.as_ref()));
            Ok(true)
        }
        TriggerKind::TableUpdate => {
            let seen = snapshots(uow, &trigger.tables).await?;
            Ok(schedule.observe_tables(seen, trigger.min_interval_seconds, now))
        }
        _ => Ok(false),
    }
}

impl WorkflowService {
    /// Fire one due schedule in its tenant's transaction. Returns whether a
    /// run was recorded (a skipped one included).
    pub(super) async fn fire(&self, item: WorkItem) -> AppResult<bool> {
        let mut uow = self.core.begin(item.tenant).await?;
        let Some(wf) = uow.workflows().lock(item.workflow_id).await? else {
            return Ok(false);
        };
        let Some(mut schedule) = uow.workflows().lock_schedule(wf.id).await? else {
            return Ok(false);
        };
        if wf.paused || schedule.kind != wf.settings.trigger.kind {
            return Ok(false);
        }
        let before = schedule.clone();
        let fire = due(&self.core, uow.as_mut(), &wf, &mut schedule).await?;
        if fire {
            // Validation guarantees a default for every parameter of a scheduled workflow.
            let values = params::resolve(&wf.settings.parameters, &BTreeMap::new())?;
            new_run(&self.core, uow.as_mut(), &wf, (schedule.kind, values), None).await?;
        }
        if schedule != before {
            uow.workflows().save_schedule(&schedule).await?;
        }
        uow.commit().await?;
        Ok(fire)
    }
}
