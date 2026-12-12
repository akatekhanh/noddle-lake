//! WorkflowSettings as the request sent them, and their parsing into the
//! validated definition.

use uuid::Uuid;

use lake_kernel::domain::DomainError;

use super::super::params::ParamType;
use super::{
    DEFAULT_RETRY_DELAY_SECS, Parameter, RunIf, TaskKind, Trigger, TriggerKind, WorkflowSettings,
    WorkflowTask, invalid,
};

/// A task as the request sent it.
#[derive(Clone, Debug, Default)]
pub struct RawTask {
    pub key: String,
    pub kind: String,
    pub depends_on: Vec<String>,
    pub run_if: Option<String>,
    pub compute_id: Option<String>,
    pub sql: Option<String>,
    pub catalog: Option<String>,
    pub target_id: Option<String>,
    pub max_retries: Option<i64>,
    pub retry_delay_seconds: Option<i64>,
    pub timeout_seconds: Option<i64>,
}

/// A trigger as the request sent it.
#[derive(Clone, Debug, Default)]
pub struct RawTrigger {
    pub kind: String,
    pub cron: Option<String>,
    pub timezone: Option<String>,
    pub tables: Vec<String>,
    pub min_interval_seconds: Option<i64>,
}

/// A parameter as the request sent it.
#[derive(Clone, Debug, Default)]
pub struct RawParameter {
    pub name: String,
    pub ty: String,
    pub default: Option<String>,
}

/// WorkflowSettings as the request sent them.
#[derive(Clone, Debug, Default)]
pub struct RawSettings {
    pub name: String,
    pub description: Option<String>,
    pub run_as: Option<String>,
    pub tasks: Vec<RawTask>,
    pub trigger: Option<RawTrigger>,
    pub parameters: Vec<RawParameter>,
    pub max_concurrent_runs: Option<i64>,
}

fn uuid_field(raw: Option<&str>, field: &str, key: &str) -> Result<Option<Uuid>, DomainError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => Uuid::parse_str(s)
            .map(Some)
            .map_err(|_| invalid(format!("task {key}: {field} must be a UUID"))),
    }
}

fn non_empty(raw: Option<String>) -> Option<String> {
    raw.filter(|s| !s.trim().is_empty())
}

impl RawTask {
    fn parse(self) -> Result<WorkflowTask, DomainError> {
        let key = self.key;
        let compute_id = uuid_field(self.compute_id.as_deref(), "compute_id", &key)?;
        let target_id = uuid_field(self.target_id.as_deref(), "target_id", &key)?;
        Ok(WorkflowTask {
            kind: TaskKind::parse(&self.kind)?,
            depends_on: self.depends_on,
            run_if: self
                .run_if
                .as_deref()
                .map(RunIf::parse)
                .transpose()?
                .unwrap_or_default(),
            compute_id,
            sql: non_empty(self.sql),
            catalog: non_empty(self.catalog),
            target_id,
            max_retries: self.max_retries.unwrap_or(0),
            retry_delay_seconds: self.retry_delay_seconds.unwrap_or(DEFAULT_RETRY_DELAY_SECS),
            timeout_seconds: self.timeout_seconds.unwrap_or(0),
            key,
        })
    }
}

impl RawTrigger {
    fn parse(self) -> Result<Trigger, DomainError> {
        Ok(Trigger {
            kind: TriggerKind::parse(&self.kind)?,
            cron: non_empty(self.cron),
            timezone: non_empty(self.timezone).unwrap_or_else(|| "UTC".into()),
            tables: self.tables,
            min_interval_seconds: self.min_interval_seconds.unwrap_or(0),
        })
    }
}

impl RawSettings {
    /// Parse and validate; the run-as principal stays with the caller.
    pub fn parse(self) -> Result<WorkflowSettings, DomainError> {
        let mut tasks = Vec::with_capacity(self.tasks.len());
        for t in self.tasks {
            tasks.push(t.parse()?);
        }
        let mut parameters = Vec::with_capacity(self.parameters.len());
        for p in self.parameters {
            parameters.push(Parameter {
                ty: ParamType::parse(&p.ty)?,
                name: p.name,
                default: p.default,
            });
        }
        let settings = WorkflowSettings {
            name: self.name.trim().to_string(),
            description: self.description,
            tasks,
            trigger: self
                .trigger
                .map(RawTrigger::parse)
                .transpose()?
                .unwrap_or_default(),
            parameters,
            max_concurrent_runs: self.max_concurrent_runs.unwrap_or(1),
        };
        settings.validate()?;
        Ok(settings)
    }
}
