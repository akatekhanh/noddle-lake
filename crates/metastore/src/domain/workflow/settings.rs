//! A workflow's definition (openapi WorkflowSettings): tasks, trigger,
//! parameters and limits, parsed from the raw request and validated as a
//! whole, so a stored workflow is always a valid DAG.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

use super::cron::CronSchedule;
use super::dag;
use super::params::{self, ParamType};

#[path = "settings_raw.rs"]
mod raw;

pub use raw::{RawParameter, RawSettings, RawTask, RawTrigger};

/// Most tasks one workflow may have.
pub const MAX_TASKS: usize = 100;
/// Most retries one task may ask for.
pub const MAX_RETRIES: i64 = 100;
/// Upper bound of max_concurrent_runs.
pub const MAX_CONCURRENT_RUNS: i64 = 1000;
/// One day: the longest retry delay.
pub const MAX_RETRY_DELAY_SECS: i64 = 86_400;
const MAX_NAME_LEN: usize = 255;
const DEFAULT_RETRY_DELAY_SECS: i64 = 60;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// What a task runs (business-spec workflows.task_kinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Sql,
    MartRefresh,
    SyncedTableRefresh,
    ChangeFeedRefresh,
    RunWorkflow,
}

impl TaskKind {
    pub const ALL: [TaskKind; 5] = [
        TaskKind::Sql,
        TaskKind::MartRefresh,
        TaskKind::SyncedTableRefresh,
        TaskKind::ChangeFeedRefresh,
        TaskKind::RunWorkflow,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TaskKind::Sql => "sql",
            TaskKind::MartRefresh => "mart_refresh",
            TaskKind::SyncedTableRefresh => "synced_table_refresh",
            TaskKind::ChangeFeedRefresh => "change_feed_refresh",
            TaskKind::RunWorkflow => "run_workflow",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        TaskKind::ALL
            .into_iter()
            .find(|k| k.as_str() == raw)
            .ok_or_else(|| invalid(format!("unknown task kind {raw:?}")))
    }
}

/// When a task with dependencies starts (WorkflowTask.run_if).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunIf {
    #[default]
    AllSucceeded,
    AllDone,
    AtLeastOneFailed,
}

impl RunIf {
    pub const ALL: [RunIf; 3] = [RunIf::AllSucceeded, RunIf::AllDone, RunIf::AtLeastOneFailed];

    pub fn as_str(self) -> &'static str {
        match self {
            RunIf::AllSucceeded => "all_succeeded",
            RunIf::AllDone => "all_done",
            RunIf::AtLeastOneFailed => "at_least_one_failed",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        RunIf::ALL
            .into_iter()
            .find(|k| k.as_str() == raw)
            .ok_or_else(|| invalid(format!("unknown run_if {raw:?}")))
    }
}

/// What starts runs (business-spec workflows.triggers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKind {
    #[default]
    Manual,
    Cron,
    TableUpdate,
}

impl TriggerKind {
    pub const ALL: [TriggerKind; 3] = [
        TriggerKind::Manual,
        TriggerKind::Cron,
        TriggerKind::TableUpdate,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TriggerKind::Manual => "manual",
            TriggerKind::Cron => "cron",
            TriggerKind::TableUpdate => "table_update",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        TriggerKind::ALL
            .into_iter()
            .find(|k| k.as_str() == raw)
            .ok_or_else(|| invalid(format!("unknown trigger kind {raw:?}")))
    }
}

/// One task of the DAG.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowTask {
    pub key: String,
    pub kind: TaskKind,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub run_if: RunIf,
    /// None: the workspace's default compute.
    #[serde(default)]
    pub compute_id: Option<Uuid>,
    /// Kind sql: the statement; parameters bind as literals via :name.
    #[serde(default)]
    pub sql: Option<String>,
    /// Kind sql: the default catalog.
    #[serde(default)]
    pub catalog: Option<String>,
    /// The mart, synced table, change feed or workflow the other kinds act on.
    #[serde(default)]
    pub target_id: Option<Uuid>,
    pub max_retries: i64,
    pub retry_delay_seconds: i64,
    /// 0 = none.
    pub timeout_seconds: i64,
}

/// The trigger of a workflow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trigger {
    pub kind: TriggerKind,
    #[serde(default)]
    pub cron: Option<String>,
    pub timezone: String,
    /// Watched catalog.schema.table names (table_update).
    #[serde(default)]
    pub tables: Vec<String>,
    #[serde(default)]
    pub min_interval_seconds: i64,
}

impl Default for Trigger {
    fn default() -> Self {
        Trigger {
            kind: TriggerKind::Manual,
            cron: None,
            timezone: "UTC".into(),
            tables: vec![],
            min_interval_seconds: 0,
        }
    }
}

/// A typed parameter with an optional default (WorkflowParameter).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: ParamType,
    #[serde(default)]
    pub default: Option<String>,
}

/// Everything a caller sets on a workflow except its run-as principal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowSettings {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub tasks: Vec<WorkflowTask>,
    #[serde(default)]
    pub trigger: Trigger,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    pub max_concurrent_runs: i64,
}

/// A stored workflow.
#[derive(Clone, Debug, PartialEq)]
pub struct Workflow {
    pub id: Uuid,
    pub workspace_id: Uuid,
    /// IS_OWNER.
    pub owner: String,
    /// Every task runs as this principal.
    pub run_as: String,
    pub settings: WorkflowSettings,
    pub paused: bool,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    pub updated_at: DateTime<Utc>,
}

/// Listing position: name, then id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowKey {
    pub name: String,
    pub id: Uuid,
}

impl WorkflowKey {
    pub fn of(w: &Workflow) -> Self {
        WorkflowKey {
            name: w.settings.name.clone(),
            id: w.id,
        }
    }

    /// `<id>:<name>`; ids hold no colon, names may.
    pub fn encode(&self) -> String {
        format!("{}:{}", self.id, self.name)
    }

    pub fn decode(raw: &str) -> Result<Self, DomainError> {
        let bad = || invalid("malformed page_token");
        let (id, name) = raw.split_once(':').ok_or_else(bad)?;
        Ok(WorkflowKey {
            name: name.to_string(),
            id: Uuid::parse_str(id).map_err(|_| bad())?,
        })
    }
}

impl WorkflowSettings {
    /// Every rule of business-spec workflows that needs no lookup: the
    /// DAG, each task's fields, the trigger, the parameters and the limits.
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.name.is_empty() || self.name.len() > MAX_NAME_LEN {
            return Err(invalid(format!(
                "name must be 1 to {MAX_NAME_LEN} characters"
            )));
        }
        if self.tasks.is_empty() || self.tasks.len() > MAX_TASKS {
            return Err(invalid(format!("a workflow has 1 to {MAX_TASKS} tasks")));
        }
        if !(1..=MAX_CONCURRENT_RUNS).contains(&self.max_concurrent_runs) {
            return Err(invalid(format!(
                "max_concurrent_runs must be between 1 and {MAX_CONCURRENT_RUNS}"
            )));
        }
        for t in &self.tasks {
            validate_task(t)?;
        }
        dag::order(&self.tasks)?;
        self.validate_parameters()?;
        self.validate_trigger()
    }

    fn validate_parameters(&self) -> Result<(), DomainError> {
        let mut seen = BTreeSet::new();
        for p in &self.parameters {
            params::check_name(&p.name)?;
            if !seen.insert(p.name.as_str()) {
                return Err(invalid(format!("parameter {} is declared twice", p.name)));
            }
            if let Some(d) = &p.default {
                params::literal(p.ty, d)
                    .map_err(|e| invalid(format!("parameter {}: default {e}", p.name)))?;
            } else if self.trigger.kind != TriggerKind::Manual {
                // Nobody passes values to a scheduled run.
                return Err(invalid(format!(
                    "parameter {} needs a default: {} runs take no parameters",
                    p.name,
                    self.trigger.kind.as_str()
                )));
            }
        }
        Ok(())
    }

    fn validate_trigger(&self) -> Result<(), DomainError> {
        let t = &self.trigger;
        if t.min_interval_seconds < 0 {
            return Err(invalid("trigger.min_interval_seconds must not be negative"));
        }
        match t.kind {
            TriggerKind::Manual => Ok(()),
            TriggerKind::Cron => {
                let expr = t
                    .cron
                    .as_deref()
                    .ok_or_else(|| invalid("a cron trigger needs trigger.cron"))?;
                CronSchedule::parse(expr).map(drop)
            }
            TriggerKind::TableUpdate => {
                if t.tables.is_empty() {
                    return Err(invalid("a table_update trigger watches at least one table"));
                }
                for name in &t.tables {
                    if name.split('.').filter(|p| !p.is_empty()).count() != 3 {
                        return Err(invalid(format!(
                            "trigger.tables: {name:?} is not catalog.schema.table"
                        )));
                    }
                }
                Ok(())
            }
        }
    }

    pub fn task(&self, key: &str) -> Option<&WorkflowTask> {
        self.tasks.iter().find(|t| t.key == key)
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 100
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn validate_task(t: &WorkflowTask) -> Result<(), DomainError> {
    let key = &t.key;
    if !valid_key(key) {
        return Err(invalid(format!(
            "task key {key:?} must be 1 to 100 of [a-z0-9_-]"
        )));
    }
    if !(0..=MAX_RETRIES).contains(&t.max_retries) {
        return Err(invalid(format!(
            "task {key}: max_retries must be 0 to {MAX_RETRIES}"
        )));
    }
    if !(0..=MAX_RETRY_DELAY_SECS).contains(&t.retry_delay_seconds) {
        return Err(invalid(format!(
            "task {key}: retry_delay_seconds must be 0 to {MAX_RETRY_DELAY_SECS}"
        )));
    }
    if t.timeout_seconds < 0 {
        return Err(invalid(format!(
            "task {key}: timeout_seconds must not be negative"
        )));
    }
    match t.kind {
        TaskKind::Sql if t.sql.is_none() || t.catalog.is_none() => Err(invalid(format!(
            "task {key}: a sql task needs sql and catalog"
        ))),
        TaskKind::Sql => Ok(()),
        _ if t.target_id.is_none() => Err(invalid(format!(
            "task {key}: a {} task needs target_id",
            t.kind.as_str()
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
