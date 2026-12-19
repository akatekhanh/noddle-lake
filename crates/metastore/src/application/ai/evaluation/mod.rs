//! Evaluation datasets and runs (phase 17, business-spec ai.evaluation):
//! definitions only (M1). A dataset is a lake table registered by id; a
//! run is a job of kind evaluation run as its creator (`job` rebuilds its
//! spec at claim), whose result carries per-scorer counts. Rows, answers,
//! judge prompts and rationales stay in the data plane.
//!
//! Who may do what is decided as the caller: SELECT on the dataset's table
//! (registering, running, listing), CREATE TABLE on its schema (creating it
//! empty, running - the run writes its result table there), CAN_QUERY on
//! the candidate and judge endpoints, CAN_USE on a named job compute; the
//! job's CAN_VIEW for reading a run. These are explain questions about the
//! caller, like the inference tables'; x-authz lists the operation's own.

pub mod job;

use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::{AiService, has_privilege, load_endpoint};
use crate::application::{compute, jobs};
use crate::domain::ai::ServingLevel;
use crate::domain::ai::config::check_name;
use crate::domain::ai::evaluation::{
    DATASET_COLUMNS, EVALUATION_COLUMNS, EvaluationDataset, EvaluationRun, Scorer, ScorerCounts,
    check_run, check_scorers, counts, dataset_columns, iceberg_schema, results_table,
};
use crate::domain::{Job, JobKind, JobStatus};
use crate::ports::UnitOfWork;
use lake_catalog::application::iceberg::CreateTable;
use lake_catalog::application::resolve;
use lake_catalog::domain::Table;
use lake_kernel::application::authz::{Guard, OperationChecks, Question};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal};

/// operationId -> x-authz of the evaluation operations (openapi tag ai).
pub const EVALUATION_OPERATION_CHECKS: OperationChecks = &[
    (
        "listEvaluationDatasets",
        &["check workspace MEMBER", "filter table SELECT"],
    ),
    ("createEvaluationDataset", &["check workspace MEMBER"]),
    ("deleteEvaluationDataset", &["check workspace MEMBER"]),
    (
        "listEvaluationRuns",
        &["check workspace MEMBER", "filter job CAN_VIEW"],
    ),
    ("createEvaluationRun", &["check workspace MEMBER"]),
    ("getEvaluationRun", &["check job CAN_VIEW"]),
];

const MEMBER: &str = "check workspace MEMBER";

/// A dataset with its table's current name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatasetView {
    pub dataset: EvaluationDataset,
    pub table: String,
}

/// A run with its job's state and, once it succeeded, its counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunView {
    pub run: EvaluationRun,
    pub dataset_table: String,
    pub state: JobStatus,
    pub error: Option<String>,
    pub rows: Option<i64>,
    pub failed_rows: Option<i64>,
    pub results: Vec<ScorerCounts>,
}

/// createEvaluationRun's request.
#[derive(Clone, Debug)]
pub struct NewRun {
    pub dataset_id: String,
    pub candidate_endpoint: String,
    pub judge_endpoint: Option<String>,
    pub scorers: Vec<Scorer>,
    pub label: Option<String>,
    pub max_rows: Option<i32>,
    pub compute_id: Option<String>,
}

fn dataset_missing(id: &str) -> AppError {
    AppError::not_found(Missing::Object("evaluation dataset"), id)
}

fn run_missing(id: &str) -> AppError {
    AppError::not_found(Missing::Object("evaluation run"), id)
}

fn denied(privilege: &str, what: &str) -> AppError {
    AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: you do not have {privilege} on {what}."
    ))
}

/// `catalog`, `schema`, `table` of a three-level name.
fn three(full: &str) -> AppResult<(&str, &str, &str)> {
    let mut parts = full.splitn(3, '.');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(c), Some(s), Some(t)) if !c.is_empty() && !s.is_empty() && !t.is_empty() => {
            Ok((c, s, t))
        }
        _ => Err(AppError::invalid(
            "INVALID_PARAMETER_VALUE: name the table as catalog.schema.table",
        )),
    }
}

/// Whether the caller holds CAN_QUERY on endpoint `name` (NOT_FOUND when
/// it does not exist).
async fn can_query(g: &Guard<'_>, uow: &mut dyn UnitOfWork, name: &str) -> AppResult<()> {
    check_name("endpoint", name)?;
    let e = load_endpoint(uow, name).await?;
    let q = Question::new(
        ServingLevel::CanQuery.check_relation(),
        AuthzKind::ServingEndpoint,
        e.id,
    );
    if g.explain(&g.principal().name, &[q]).await?.first() == Some(&true) {
        return Ok(());
    }
    Err(denied("CAN_QUERY", &format!("serving endpoint {name}")))
}

/// The caller's rights for a run (SELECT on the dataset's table, CREATE
/// TABLE on its schema, CAN_QUERY on the candidate and the judge); the
/// agent version the candidate serves, if any.
async fn run_rights(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    table: &Table,
    (candidate, judge): (&str, Option<&str>),
) -> AppResult<Option<String>> {
    let me = &g.principal().name;
    if !has_privilege(g, me, (AuthzKind::Table, table.id), "SELECT").await? {
        return Err(denied("SELECT", &format!("table {}", table.full_name())));
    }
    let schema = (AuthzKind::Schema, table.schema_id);
    if !has_privilege(g, me, schema, "CREATE TABLE").await? {
        let at = format!("schema {}.{}", table.catalog_name, table.schema_name);
        return Err(denied("CREATE TABLE", &at));
    }
    can_query(g, uow, candidate).await?;
    if let Some(j) = judge {
        can_query(g, uow, j).await?;
    }
    let entity = load_endpoint(uow, candidate).await?;
    Ok(super::agents::served_agents(uow, &entity.config)
        .await
        .ok()
        .and_then(|a| a.into_iter().next())
        .map(|a| format!("{}/{}", a.model, a.version)))
}

async fn is_admin(g: &Guard<'_>, p: &Principal) -> AppResult<bool> {
    let q = Question::new(
        "can_workspace_admin",
        AuthzKind::Workspace,
        p.tenant.workspace_id,
    );
    Ok(g.explain(&p.name, &[q]).await?.first() == Some(&true))
}

/// A run request's scorers, row cap and judge endpoint, checked.
fn checked(req: &NewRun) -> AppResult<(Vec<Scorer>, i32, Option<String>)> {
    let scorers = check_scorers(req.scorers.clone())?;
    let max_rows = check_run(req.label.as_deref(), req.max_rows)?;
    let judge = req
        .judge_endpoint
        .as_deref()
        .map(str::trim)
        .filter(|j| !j.is_empty())
        .map(String::from);
    if judge.is_none() && scorers.iter().any(|s| s.kind.is_judge()) {
        return Err(AppError::invalid(
            "INVALID_PARAMETER_VALUE: an LLM judge scorer needs judge_endpoint",
        ));
    }
    Ok((scorers, max_rows, judge))
}

/// The run view of `run` and its job (None: the job is gone).
fn run_view(run: EvaluationRun, job: Option<Job>, dataset_table: String) -> RunView {
    let (state, error, result) = match job {
        Some(j) => (j.status, j.error, j.result),
        None => (
            JobStatus::Failed,
            Some("the run's job no longer exists".into()),
            None,
        ),
    };
    let (rows, failed_rows, results) = counts(result.as_ref(), &run.scorers);
    RunView {
        run,
        dataset_table,
        state,
        error,
        rows,
        failed_rows,
        results,
    }
}

async fn table_name(uow: &mut dyn UnitOfWork, id: Uuid) -> AppResult<String> {
    Ok(uow
        .tables()
        .table_by_id(id)
        .await?
        .map_or_else(|| "(dropped)".to_string(), |t| t.full_name()))
}

impl AiService {
    /// Datasets of the workspace whose table the caller may SELECT.
    pub async fn list_datasets(&self, p: &Principal) -> AppResult<Vec<DatasetView>> {
        let g = self.core.guard("listEvaluationDatasets", p).await?;
        g.check(MEMBER, AuthzKind::Workspace, p.tenant.workspace_id)
            .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut found: Vec<(EvaluationDataset, Table)> = Vec::new();
        for d in uow.evaluations().datasets().await? {
            if let Some(t) = uow.tables().table_by_id(d.table_id).await? {
                found.push((d, t));
            }
        }
        let ids: Vec<Uuid> = found.iter().map(|(_, t)| t.id).collect();
        let allowed = g
            .filter("filter table SELECT", AuthzKind::Table, &ids)
            .await?;
        Ok(found
            .into_iter()
            .zip(allowed)
            .filter(|(_, ok)| *ok)
            .map(|((dataset, t), _)| DatasetView {
                dataset,
                table: t.full_name(),
            })
            .collect())
    }

    /// Register `table` as a dataset; with `create` make it empty first.
    pub async fn create_dataset(
        &self,
        p: &Principal,
        table: &str,
        create: bool,
    ) -> AppResult<DatasetView> {
        let g = self.core.guard("createEvaluationDataset", p).await?;
        g.check(MEMBER, AuthzKind::Workspace, p.tenant.workspace_id)
            .await?;
        let (c, s, t) = three(table.trim())?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (t, columns, ops) = if create {
            let (catalog, schema) = resolve::schema(uow.as_mut(), c, s).await?;
            if !has_privilege(&g, &p.name, (AuthzKind::Schema, schema.id), "CREATE TABLE").await? {
                return Err(denied("CREATE TABLE", &format!("schema {c}.{s}")));
            }
            let req = CreateTable {
                name: t.to_string(),
                location: None,
                schema: serde_json::from_value(iceberg_schema(DATASET_COLUMNS))
                    .map_err(|e| AppError::internal(format!("dataset schema: {e}")))?,
                partition_spec: None,
                write_order: None,
                stage_create: false,
                properties: BTreeMap::from([(
                    "comment".to_string(),
                    "Evaluation dataset: one example per row.".to_string(),
                )]),
            };
            let (table, ops) = self
                .iceberg
                .create_in(uow.as_mut(), p, (&catalog, &schema), req)
                .await?;
            let columns = EVALUATION_COLUMNS.iter().map(|c| c.to_string()).collect();
            (table, columns, ops)
        } else {
            let (_, _, table) = resolve::table(uow.as_mut(), c, s, t, false).await?;
            if !has_privilege(&g, &p.name, (AuthzKind::Table, table.id), "SELECT").await? {
                return Err(denied("SELECT", &format!("table {}", table.full_name())));
            }
            let columns = dataset_columns(table.metadata.as_ref())?;
            (table, columns, vec![])
        };
        if uow.evaluations().dataset_by_table(t.id).await?.is_some() {
            return Err(AppError::AlreadyExists(format!(
                "ALREADY_EXISTS: table {} is already an evaluation dataset",
                t.full_name()
            )));
        }
        let dataset = EvaluationDataset {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            table_id: t.id,
            columns,
            created_at: self.core.now(),
            created_by: p.name.clone(),
        };
        uow.evaluations().insert_dataset(&dataset).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(DatasetView {
            dataset,
            table: t.full_name(),
        })
    }

    /// Unregister a dataset (its creator or a WORKSPACE_ADMIN).
    pub async fn delete_dataset(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.core.guard("deleteEvaluationDataset", p).await?;
        g.check(MEMBER, AuthzKind::Workspace, p.tenant.workspace_id)
            .await?;
        let uuid = Uuid::parse_str(id).map_err(|_| dataset_missing(id))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let d = uow
            .evaluations()
            .dataset(uuid)
            .await?
            .ok_or_else(|| dataset_missing(id))?;
        if d.created_by != p.name && !is_admin(&g, p).await? {
            return Err(AppError::PermissionDenied(
                "PERMISSION_DENIED: only the dataset's creator or a WORKSPACE_ADMIN unregisters it."
                    .into(),
            ));
        }
        uow.evaluations().delete_dataset(uuid).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// The run's job, run as the caller on `on` (else the default compute).
    async fn queue(
        &self,
        uow: &mut dyn UnitOfWork,
        p: &Principal,
        (id, table): (Uuid, &Table),
        on: Option<crate::domain::compute::Compute>,
    ) -> AppResult<Job> {
        let payload = json!({
            "evaluation_run_id": id.to_string(),
            "catalog": table.catalog_name,
            "source_table": table.full_name(),
        });
        // One attempt: a retried run would score its rows twice.
        let new = (JobKind::Evaluation, payload, 1);
        let job = jobs::record(&self.core, uow, p, None, new).await?;
        compute::place_job(&self.core, uow, p.tenant, job.id, on).await?;
        Ok(job)
    }

    /// Queue a run of `req` as the caller.
    pub async fn create_run(&self, p: &Principal, req: NewRun) -> AppResult<RunView> {
        let g = self.core.guard("createEvaluationRun", p).await?;
        g.check(MEMBER, AuthzKind::Workspace, p.tenant.workspace_id)
            .await?;
        let (scorers, max_rows, judge) = checked(&req)?;
        let dataset_id =
            Uuid::parse_str(&req.dataset_id).map_err(|_| dataset_missing(&req.dataset_id))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let d = uow
            .evaluations()
            .dataset(dataset_id)
            .await?
            .ok_or_else(|| dataset_missing(&req.dataset_id))?;
        let table = uow.tables().table_by_id(d.table_id).await?.ok_or_else(|| {
            AppError::FailedPrecondition(
                "FAILED_PRECONDITION: the dataset's table was dropped.".into(),
            )
        })?;
        let full = table.full_name();
        let candidate = req.candidate_endpoint.trim().to_string();
        let candidate_entity =
            run_rights(&g, uow.as_mut(), &table, (&candidate, judge.as_deref())).await?;
        let on = match req.compute_id.as_deref().filter(|c| !c.is_empty()) {
            Some(id) => Some(compute::usable_for_jobs(&g, uow.as_mut(), id).await?),
            None => None,
        };
        let id = self.core.new_id();
        let job = self.queue(uow.as_mut(), p, (id, &table), on).await?;
        let run = EvaluationRun {
            id,
            workspace_id: p.tenant.workspace_id,
            dataset_id,
            dataset_table_id: table.id,
            candidate_endpoint: candidate,
            candidate_entity,
            judge_endpoint: judge,
            scorers,
            label: req
                .label
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty()),
            max_rows,
            results_table: results_table(&full, id),
            job_id: job.id,
            created_at: self.core.now(),
            created_by: p.name.clone(),
        };
        uow.evaluations().insert_run(&run).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(run_view(run, Some(job), full))
    }

    /// Runs of the workspace (of one dataset) whose job the caller may view.
    pub async fn list_runs(&self, p: &Principal, dataset: Option<&str>) -> AppResult<Vec<RunView>> {
        let g = self.core.guard("listEvaluationRuns", p).await?;
        g.check(MEMBER, AuthzKind::Workspace, p.tenant.workspace_id)
            .await?;
        let dataset = match dataset.filter(|d| !d.is_empty()) {
            Some(d) => Some(Uuid::parse_str(d).map_err(|_| dataset_missing(d))?),
            None => None,
        };
        let mut uow = self.core.begin(p.tenant).await?;
        let runs = uow.evaluations().runs(dataset).await?;
        let ids: Vec<Uuid> = runs.iter().map(|r| r.job_id).collect();
        let allowed = g
            .filter("filter job CAN_VIEW", AuthzKind::Job, &ids)
            .await?;
        let mut out = Vec::new();
        for (run, ok) in runs.into_iter().zip(allowed) {
            if !ok {
                continue;
            }
            let job = uow.jobs().get(run.job_id).await?;
            let name = table_name(uow.as_mut(), run.dataset_table_id).await?;
            out.push(run_view(run, job, name));
        }
        Ok(out)
    }

    /// One run, for a caller who may view its job.
    pub async fn get_run(&self, p: &Principal, id: &str) -> AppResult<RunView> {
        let g = self.core.guard("getEvaluationRun", p).await?;
        let uuid = Uuid::parse_str(id).map_err(|_| run_missing(id))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let run = uow
            .evaluations()
            .run(uuid)
            .await?
            .ok_or_else(|| run_missing(id))?;
        if !g
            .allowed("check job CAN_VIEW", AuthzKind::Job, run.job_id)
            .await?
        {
            return Err(run_missing(id));
        }
        let job = uow.jobs().get(run.job_id).await?;
        let name = table_name(uow.as_mut(), run.dataset_table_id).await?;
        Ok(run_view(run, job, name))
    }
}

/// openapi EvaluationRun of a view (the HTTP body).
pub fn run_json(v: &RunView) -> Value {
    let r = &v.run;
    json!({
        "id": r.id,
        "dataset_id": r.dataset_id,
        "dataset_table": v.dataset_table,
        "candidate_endpoint": r.candidate_endpoint,
        "candidate_entity": r.candidate_entity,
        "judge_endpoint": r.judge_endpoint,
        "scorers": r.scorers,
        "label": r.label,
        "max_rows": r.max_rows,
        "results_table": r.results_table,
        "job_id": r.job_id,
        "state": v.state.as_str(),
        "error": v.error,
        "rows": v.rows,
        "failed_rows": v.failed_rows,
        "results": v.results.iter().map(|c| json!({
            "scorer": c.scorer, "passed": c.passed, "failed": c.failed, "skipped": c.skipped,
        })).collect::<Vec<_>>(),
        "created_by": r.created_by,
        "created_at": r.created_at.timestamp_millis(),
    })
}

/// openapi EvaluationDataset of a view.
pub fn dataset_json(v: &DatasetView) -> Value {
    json!({
        "id": v.dataset.id,
        "table": v.table,
        "columns": v.dataset.columns,
        "created_by": v.dataset.created_by,
        "created_at": v.dataset.created_at.timestamp_millis(),
    })
}
