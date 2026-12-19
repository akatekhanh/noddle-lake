//! Refreshes (AC-AI17-22): the profile and drift SQL rendered from the
//! definition and the table's current schema, queued as sql jobs in the
//! monitor's workspace that run as the monitor's owner (the starter owns
//! the jobs), and the history with states settled from the jobs.

use chrono::{DateTime, Utc};
use serde_json::json;

use super::tables::metric_table;
use super::{QualityService, checked, missing, monitored_table};
use crate::application::jobs::{DEFAULT_MAX_ATTEMPTS, enqueue_as};
use crate::domain::JobKind;
use crate::domain::quality::{MonitorRefresh, RefreshState, RefreshTrigger, StoredMonitor};
use crate::ports::UnitOfWork;
use lake_catalog::application::resolve;
use lake_catalog::domain::monitor::sql::{Baseline, RefreshPlan};
use lake_catalog::domain::monitor::{Checked, table_columns};
use lake_catalog::domain::{Catalog, Table, TableFullName};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// Most refreshes listQualityMonitorRefreshes returns.
pub const MAX_REFRESHES: usize = 100;
/// The alias a sql job's worker attaches its catalog as.
const ALIAS: &str = "lake";

fn precondition(msg: impl std::fmt::Display) -> AppError {
    AppError::FailedPrecondition(format!("FAILED_PRECONDITION: {msg}"))
}

/// Settle `r` from its jobs (read in the current tenant) and save it when
/// its state changed.
pub(super) async fn settle(
    uow: &mut dyn UnitOfWork,
    r: &mut MonitorRefresh,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if !r.state.is_active() {
        return Ok(false);
    }
    let mut jobs = Vec::new();
    for id in r.job_ids() {
        jobs.push(uow.jobs().get(id).await?);
    }
    let changed = r.settle(&jobs, now);
    if changed {
        uow.quality_monitors().save_refresh(r).await?;
    }
    Ok(changed)
}

/// The baseline of a refresh: resolved now, with the profiled columns it
/// has with the same kind.
async fn baseline(uow: &mut dyn UnitOfWork, checked: &Checked) -> AppResult<Option<Baseline>> {
    let Some(raw) = &checked.baseline else {
        return Ok(None);
    };
    let n = TableFullName::parse(raw)?;
    let (_, s, b) = match resolve::table_by_name(uow, &n, false).await {
        Ok(found) => found,
        Err(AppError::NotFound(..)) => {
            return Err(precondition(format!(
                "the baseline table {raw} does not exist"
            )));
        }
        Err(e) => return Err(e),
    };
    let columns = table_columns(b.metadata.as_ref());
    let shared = checked
        .columns
        .iter()
        .filter(|(name, kind)| {
            columns
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(name) && c.kind() == Some(*kind))
        })
        .cloned()
        .collect();
    Ok(Some(Baseline {
        schema: s.name,
        table: b.name,
        columns: shared,
    }))
}

impl QualityService {
    /// The refresh's statements, from the definition and the tables as
    /// they are now.
    async fn statements(
        &self,
        uow: &mut dyn UnitOfWork,
        t: &Table,
        m: &StoredMonitor,
    ) -> AppResult<Vec<String>> {
        let checked = checked(&m.definition, t).map_err(|e| {
            precondition(format!(
                "the table's columns no longer fit the monitor ({e}); update it"
            ))
        })?;
        let profile = metric_table(uow, m.profile_table_id, "profile").await?;
        let drift = metric_table(uow, m.drift_table_id, "drift").await?;
        let plan = RefreshPlan {
            alias: ALIAS,
            table: (&t.schema_name, &t.name),
            profile_table: (&profile.schema_name, &profile.name),
            drift_table: (&drift.schema_name, &drift.name),
            baseline: baseline(uow, &checked).await?,
            checked: &checked,
            refreshed_at: self.core.now().naive_utc(),
        };
        Ok(plan.statements())
    }

    /// Queue a refresh in `uow`: one sql job per statement, run as the
    /// monitor's owner and owned by `starter`, in the monitor's workspace.
    pub(super) async fn start(
        &self,
        uow: &mut dyn UnitOfWork,
        starter: &Principal,
        (c, t): (&Catalog, &Table),
        (m, trigger): (&StoredMonitor, RefreshTrigger),
    ) -> AppResult<MonitorRefresh> {
        let statements = self.statements(uow, t, m).await?;
        let mut jobs = Vec::new();
        for (sql, part) in statements.into_iter().zip(["profile", "drift"]) {
            let payload = json!({
                "catalog": c.name,
                "sql": sql,
                "quality_monitor": t.full_name(),
                "part": part,
            });
            let job = enqueue_as(
                &self.core,
                uow,
                starter,
                Some(&m.owner),
                (JobKind::Sql, payload, DEFAULT_MAX_ATTEMPTS),
            )
            .await?;
            jobs.push(job.id);
        }
        let refresh = MonitorRefresh {
            id: self.core.new_id(),
            workspace_id: m.workspace_id,
            table_id: t.id,
            trigger,
            state: RefreshState::Pending,
            profile_job: jobs[0],
            drift_job: jobs.get(1).copied(),
            error: None,
            created_at: self.core.now(),
            created_by: starter.name.clone(),
            finished_at: None,
        };
        uow.quality_monitors().insert_refresh(&refresh).await?;
        Ok(refresh)
    }

    /// The latest refresh, settled first when it is still active; whether
    /// one is still active after that.
    pub(super) async fn active(
        &self,
        uow: &mut dyn UnitOfWork,
        table: uuid::Uuid,
    ) -> AppResult<bool> {
        let latest = uow.quality_monitors().refreshes(table, 1).await?;
        let Some(mut r) = latest.into_iter().next() else {
            return Ok(false);
        };
        settle(uow, &mut r, self.core.now()).await?;
        Ok(r.state.is_active())
    }

    /// runQualityMonitorRefresh (AC-AI17-22): MANAGE; from the monitor's
    /// workspace; one refresh at a time.
    pub async fn run_refresh(&self, p: &Principal, full_name: &str) -> AppResult<MonitorRefresh> {
        let g = self.core.guard("runQualityMonitorRefresh", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, _, t) = monitored_table(uow.as_mut(), full_name).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        let m = uow
            .quality_monitors()
            .lock_monitor(t.id)
            .await?
            .ok_or_else(|| missing(full_name))?;
        if m.workspace_id != p.tenant.workspace_id {
            return Err(precondition(format!(
                "this monitor's refreshes run in workspace {}; refresh it from there",
                m.workspace_id
            )));
        }
        if self.active(uow.as_mut(), t.id).await? {
            return Err(precondition(
                "a refresh of this monitor is already pending or running",
            ));
        }
        let refresh = self
            .start(uow.as_mut(), p, (&c, &t), (&m, RefreshTrigger::Manual))
            .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(refresh)
    }

    /// listQualityMonitorRefreshes: READ METADATA; newest first. From the
    /// monitor's workspace, active ones are settled from their jobs first.
    pub async fn list_refreshes(
        &self,
        p: &Principal,
        full_name: &str,
    ) -> AppResult<Vec<MonitorRefresh>> {
        let g = self.core.guard("listQualityMonitorRefreshes", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = monitored_table(uow.as_mut(), full_name).await?;
        g.check("check table READ METADATA", AuthzKind::Table, t.id)
            .await?;
        let m = uow
            .quality_monitors()
            .monitor(t.id)
            .await?
            .ok_or_else(|| missing(full_name))?;
        let mut refreshes = uow
            .quality_monitors()
            .refreshes(t.id, MAX_REFRESHES)
            .await?;
        let mut changed = false;
        if m.workspace_id == p.tenant.workspace_id {
            let now = self.core.now();
            for r in refreshes.iter_mut().filter(|r| r.state.is_active()) {
                changed |= settle(uow.as_mut(), r, now).await?;
            }
        }
        if changed {
            self.core.commit(uow, p.tenant).await?;
        }
        Ok(refreshes)
    }
}
