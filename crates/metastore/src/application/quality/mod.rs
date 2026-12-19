//! Quality monitors (phase 17, business-spec quality_monitors): a profile
//! and drift monitor as a property of one table. Create, read, update and
//! delete here; refreshes (two sql jobs that run as the monitor's owner)
//! in `refresh`; the scheduler's cron slots and state settling in
//! `schedule`. Only the definition, the refresh history and job ids are
//! kept (M1): the metric rows a refresh writes go from the worker to the
//! metric tables, and from there to the browser through a SQL warehouse.

mod refresh;
mod schedule;
mod tables;

use std::sync::Arc;

use chrono::{DateTime, Utc};

use super::Core;
use crate::domain::quality::{MonitorRefresh, StoredMonitor};
use crate::domain::workflow::CronSchedule;
use crate::ports::UnitOfWork;
use lake_catalog::application::iceberg::IcebergService;
use lake_catalog::application::resolve;
use lake_catalog::domain::monitor::{
    Checked, ColumnKind, MonitorDefinition, MonitorSchedule, table_columns, validate,
};
use lake_catalog::domain::{Catalog, Schema, Table, TableFullName};
use lake_kernel::application::authz::OperationChecks;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal};

pub use schedule::TickReport;

/// operationId -> x-authz of the quality monitor operations (openapi tag
/// catalog); application::authz chains them into its tables.
pub const QUALITY_OPERATION_CHECKS: OperationChecks = &[
    ("getQualityMonitor", &["check table READ METADATA"]),
    (
        "createQualityMonitor",
        &["check table MANAGE", "check schema CREATE TABLE"],
    ),
    ("updateQualityMonitor", &["check table MANAGE"]),
    ("deleteQualityMonitor", &["check table MANAGE"]),
    (
        "listQualityMonitorRefreshes",
        &["check table READ METADATA"],
    ),
    ("runQualityMonitorRefresh", &["check table MANAGE"]),
];

/// Table types a monitor may watch (views and metric views have no rows of
/// their own to profile).
const MONITORABLE: [&str; 2] = ["MANAGED", "EXTERNAL"];

/// A monitor as getQualityMonitor answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorView {
    pub monitor: StoredMonitor,
    pub table_name: String,
    pub profile_table_name: String,
    pub drift_table_name: String,
    /// What a refresh profiles now (empty when the table's current schema
    /// no longer fits the definition).
    pub monitored: Vec<(String, ColumnKind)>,
    pub latest_refresh: Option<MonitorRefresh>,
}

#[derive(Clone)]
pub struct QualityService {
    core: Arc<Core>,
    iceberg: IcebergService,
}

fn missing(full_name: &str) -> AppError {
    AppError::not_found(
        Missing::Object("quality monitor"),
        format!("no quality monitor on table {full_name}"),
    )
}

/// A definition checked against a table, or INVALID_PARAMETER_VALUE naming
/// its first problem.
fn checked(def: &MonitorDefinition, table: &Table) -> AppResult<Checked> {
    let columns = table_columns(table.metadata.as_ref());
    validate(def, &columns).map_err(|problems| {
        let first = problems.first().map_or_else(
            || "INVALID_PARAMETER_VALUE: the definition is not valid".to_string(),
            |p| p.to_error_message(),
        );
        AppError::invalid(first)
    })
}

/// The table a monitor is on, resolved by name.
async fn monitored_table(
    uow: &mut dyn UnitOfWork,
    full_name: &str,
) -> AppResult<(Catalog, Schema, Table)> {
    let n = TableFullName::parse(full_name)?;
    resolve::table_by_name(uow, &n, false).await
}

fn ensure_monitorable(t: &Table) -> AppResult<()> {
    if MONITORABLE.contains(&t.table_type.as_str()) {
        return Ok(());
    }
    Err(AppError::invalid(format!(
        "INVALID_PARAMETER_VALUE: {} is a {}; quality monitors watch managed and external tables",
        t.full_name(),
        t.table_type.to_ascii_lowercase()
    )))
}

impl QualityService {
    pub(super) fn new(core: Arc<Core>, iceberg: IcebergService) -> Self {
        QualityService { core, iceberg }
    }

    /// The next slot of a schedule (None without one or while paused);
    /// INVALID_PARAMETER_VALUE for a bad cron or timezone.
    fn next_slot(&self, schedule: Option<&MonitorSchedule>) -> AppResult<Option<DateTime<Utc>>> {
        let Some(s) = schedule.filter(|s| !s.paused) else {
            return Ok(None);
        };
        let cron = CronSchedule::parse(&s.cron).map_err(|e| {
            AppError::invalid(format!("INVALID_PARAMETER_VALUE: schedule.cron: {e}"))
        })?;
        let zone = self.core.deps.zones.zone(&s.timezone).map_err(|e| {
            AppError::invalid(format!("INVALID_PARAMETER_VALUE: schedule.timezone: {e}"))
        })?;
        Ok(cron.next_after(self.core.now(), zone.as_ref()))
    }

    /// The baseline must be a table name of the monitored table's catalog
    /// (a refresh job attaches one catalog); it is resolved at refresh.
    fn check_baseline(def: &MonitorDefinition, catalog: &Catalog) -> AppResult<()> {
        let Some(raw) = def.baseline_table_name.as_deref().filter(|b| !b.is_empty()) else {
            return Ok(());
        };
        let n = TableFullName::parse(raw)?;
        if n.catalog.as_str() != catalog.name {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: baseline_table_name: the baseline must be in catalog {}",
                catalog.name
            )));
        }
        Ok(())
    }

    /// createQualityMonitor (AC-AI17-21).
    pub async fn create(
        &self,
        p: &Principal,
        full_name: &str,
        mut def: MonitorDefinition,
    ) -> AppResult<MonitorView> {
        let g = self.core.guard("createQualityMonitor", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, _, t) = monitored_table(uow.as_mut(), full_name).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        let out_name = def
            .output_schema_name
            .clone()
            .filter(|n| !n.is_empty())
            .ok_or_else(|| {
                AppError::invalid("INVALID_PARAMETER_VALUE: output_schema_name is required")
            })?;
        let (_, out) = resolve::schema(uow.as_mut(), &c.name, &out_name).await?;
        g.check("check schema CREATE TABLE", AuthzKind::Schema, out.id)
            .await?;
        ensure_monitorable(&t)?;
        checked(&def, &t)?;
        Self::check_baseline(&def, &c)?;
        let next_refresh_at = self.next_slot(def.schedule.as_ref())?;
        if uow.quality_monitors().monitor(t.id).await?.is_some() {
            return Err(AppError::AlreadyExists(
                "ALREADY_EXISTS: the table already has a quality monitor".into(),
            ));
        }
        def.output_schema_name = Some(out.name.clone());
        let (ids, ops) = self.metric_tables(uow.as_mut(), p, (&c, &out), &t).await?;
        let monitor = StoredMonitor {
            table_id: t.id,
            workspace_id: p.tenant.workspace_id,
            owner: p.name.clone(),
            definition: def,
            output_schema_id: out.id,
            profile_table_id: Some(ids.0),
            drift_table_id: Some(ids.1),
            next_refresh_at,
            created_at: self.core.now(),
            created_by: p.name.clone(),
            updated_at: None,
            updated_by: None,
        };
        uow.quality_monitors().insert_monitor(&monitor).await?;
        uow.outbox().enqueue(&ops).await?;
        let view = self.view(uow.as_mut(), &t, monitor).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(view)
    }

    /// getQualityMonitor: READ METADATA on the table.
    pub async fn get(&self, p: &Principal, full_name: &str) -> AppResult<MonitorView> {
        let g = self.core.guard("getQualityMonitor", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = monitored_table(uow.as_mut(), full_name).await?;
        g.check("check table READ METADATA", AuthzKind::Table, t.id)
            .await?;
        let monitor = uow
            .quality_monitors()
            .monitor(t.id)
            .await?
            .ok_or_else(|| missing(full_name))?;
        self.view(uow.as_mut(), &t, monitor).await
    }

    /// updateQualityMonitor (AC-AI17-22): MANAGE; the output schema stays.
    pub async fn update(
        &self,
        p: &Principal,
        full_name: &str,
        mut def: MonitorDefinition,
    ) -> AppResult<MonitorView> {
        let g = self.core.guard("updateQualityMonitor", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, _, t) = monitored_table(uow.as_mut(), full_name).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        let mut monitor = uow
            .quality_monitors()
            .lock_monitor(t.id)
            .await?
            .ok_or_else(|| missing(full_name))?;
        let current = monitor.definition.output_schema_name.clone();
        if def
            .output_schema_name
            .as_ref()
            .is_some_and(|o| Some(o) != current.as_ref())
        {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: output_schema_name is fixed at creation; delete and recreate the monitor to move its metric tables",
            ));
        }
        def.output_schema_name = current;
        checked(&def, &t)?;
        Self::check_baseline(&def, &c)?;
        if def.schedule != monitor.definition.schedule {
            monitor.next_refresh_at = self.next_slot(def.schedule.as_ref())?;
        }
        monitor.definition = def;
        monitor.updated_at = Some(self.core.now());
        monitor.updated_by = Some(p.name.clone());
        uow.quality_monitors().update_monitor(&monitor).await?;
        let view = self.view(uow.as_mut(), &t, monitor).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(view)
    }

    /// deleteQualityMonitor: MANAGE; the metric tables are kept.
    pub async fn delete(&self, p: &Principal, full_name: &str) -> AppResult<()> {
        let g = self.core.guard("deleteQualityMonitor", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = monitored_table(uow.as_mut(), full_name).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        if uow.quality_monitors().monitor(t.id).await?.is_none() {
            return Err(missing(full_name));
        }
        uow.quality_monitors().delete_monitor(t.id).await?;
        self.core.commit(uow, p.tenant).await
    }

    async fn view(
        &self,
        uow: &mut dyn UnitOfWork,
        t: &Table,
        monitor: StoredMonitor,
    ) -> AppResult<MonitorView> {
        let (profile, drift) = tables::current_names(uow, t, &monitor).await?;
        let monitored = checked(&monitor.definition, t)
            .map(|c| c.columns)
            .unwrap_or_default();
        let latest_refresh = uow
            .quality_monitors()
            .refreshes(t.id, 1)
            .await?
            .into_iter()
            .next();
        Ok(MonitorView {
            monitor,
            table_name: t.full_name(),
            profile_table_name: profile,
            drift_table_name: drift,
            monitored,
            latest_refresh,
        })
    }
}
