//! Warehouse statements (business-spec warehouse_queries; openapi
//! executeStatement, getStatement, cancelStatement, getStatementProfile).
//!
//! executeStatement: data token -> one read-only statement (domain::statement)
//! -> OpenFGA `can_use` on the warehouse (x-authz check compute CAN_USE) ->
//! the control plane's warehouse session (its own CAN_USE check, the warehouse
//! started when stopped, a short-lived catalog token for the caller) -> the
//! engine reads every table through the catalog as the caller, so USE
//! CATALOG, USE SCHEMA and SELECT are checked per table and a table whose
//! policies are not inert for the caller is refused (AC-WH-01; its mart is
//! read with runServingQuery). Rows stay here: the browser reads them from the
//! gateway, never through the control plane.
//!
//! A statement runs in the background; the call waits up to wait_seconds and
//! returns it finished or still pending/running, to be polled. Records live
//! in memory for `ttl` after they finish; every finished statement is
//! appended to the data plane's statement log (text and profile, M2) and its
//! M1 part is reported to the control plane (insights.query_history).

use super::federation::{Federation, Prepared};
use super::gate::TokenGate;
use super::query::{DetailedError, QueryError};
use super::run::Runner;
use crate::domain::profile::Operator;
use crate::domain::statement::{self, CheckedStatement, Defaults, Parameter};
use crate::domain::statements::{Origin, StatementRecord, Submitted};
use crate::domain::token::DataClaims;
use crate::ports::warehouse::{
    Cancel, ControlError, ControlPlane, EngineRun, StatementLog, WarehouseEngine,
};
use crate::ports::{Authorizer, StoreRef};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::watch;
use uuid::Uuid;

pub const DEFAULT_ROW_LIMIT: u32 = 10_000;
pub const MAX_ROW_LIMIT: u32 = 100_000;
pub const DEFAULT_WAIT_SECONDS: u32 = 10;
pub const MAX_WAIT_SECONDS: u32 = 50;

const NO_USE: &str = "PERMISSION_DENIED: you do not have CAN_USE on this warehouse.";
const NO_MONITOR: &str = "PERMISSION_DENIED: only the statement's author or a CAN_MONITOR holder of the warehouse may read it.";
const NO_MANAGE: &str = "PERMISSION_DENIED: only the statement's author or a CAN_MANAGE holder of the warehouse may cancel it.";

/// Epoch milliseconds.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// executeStatement as the HTTP adapter hands it over.
#[derive(Clone, Debug)]
pub struct ExecuteRequest {
    pub token: String,
    pub warehouse_id: Uuid,
    pub statement: String,
    pub catalog: Option<String>,
    pub schema: Option<String>,
    pub parameters: Vec<Parameter>,
    pub row_limit: Option<u32>,
    pub wait_seconds: Option<u32>,
}

/// getStatementProfile.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileView {
    pub statement_id: Uuid,
    pub statement: String,
    pub operators: Vec<Operator>,
}

impl From<ControlError> for QueryError {
    fn from(e: ControlError) -> Self {
        match e {
            ControlError::Unauthenticated(m) => Self::Unauthenticated(m),
            ControlError::PermissionDenied(m) => Self::PermissionDenied(m),
            ControlError::NotFound(m) => Self::NotFound(m),
            ControlError::Invalid(m) => Self::Invalid(m),
            ControlError::Unavailable(_) => Self::Unavailable(e.to_string()),
        }
    }
}

/// One statement in memory.
pub(super) struct Entry {
    pub record: StatementRecord,
    pub cancel: Cancel,
    pub done: watch::Sender<bool>,
}

/// What the statement service is built from.
pub struct StatementDeps {
    pub gate: TokenGate,
    pub authorizer: Arc<dyn Authorizer>,
    pub control: Arc<dyn ControlPlane>,
    pub engine: Arc<dyn WarehouseEngine>,
    pub log: Arc<dyn StatementLog>,
    pub clock: Clock,
    /// How long finished statements stay in memory.
    pub ttl: Duration,
}

pub(super) struct Inner {
    pub deps: StatementDeps,
    pub entries: Mutex<HashMap<Uuid, Entry>>,
}

#[derive(Clone)]
pub struct StatementService {
    inner: Arc<Inner>,
    /// Foreign catalogs (ADR-032); None reads lake catalogs only.
    federation: Option<Arc<Federation>>,
}

fn bounded(
    value: Option<u32>,
    default: u32,
    range: (u32, u32),
    name: &str,
) -> Result<u32, QueryError> {
    let v = value.unwrap_or(default);
    if (range.0..=range.1).contains(&v) {
        return Ok(v);
    }
    Err(QueryError::Invalid(format!(
        "INVALID_PARAMETER_VALUE: {name} must be between {} and {}",
        range.0, range.1
    )))
}

fn compute(id: Uuid) -> String {
    format!("compute:{id}")
}

/// row_limit and wait_seconds, defaulted and bounded.
fn limits(req: &ExecuteRequest) -> Result<(u32, u32), QueryError> {
    let row_limit = bounded(
        req.row_limit,
        DEFAULT_ROW_LIMIT,
        (1, MAX_ROW_LIMIT),
        "row_limit",
    )?;
    let wait = bounded(
        req.wait_seconds,
        DEFAULT_WAIT_SECONDS,
        (0, MAX_WAIT_SECONDS),
        "wait_seconds",
    )?;
    Ok((row_limit, wait))
}

impl StatementService {
    pub fn new(deps: StatementDeps) -> Self {
        let inner = Inner {
            deps,
            entries: Mutex::new(HashMap::new()),
        };
        Self {
            inner: Arc::new(inner),
            federation: None,
        }
    }

    /// Read foreign catalogs too (ADR-032).
    pub fn with_federation(mut self, federation: Federation) -> Self {
        self.federation = Some(Arc::new(federation));
        self
    }

    fn deps(&self) -> &StatementDeps {
        &self.inner.deps
    }

    /// The token's verified claims.
    fn verify(&self, token: &str) -> Result<DataClaims, QueryError> {
        let now = (self.deps().clock)() / 1000;
        self.deps().gate.verify(token, now)
    }

    async fn holds(
        &self,
        store: StoreRef<'_>,
        claims: &DataClaims,
        relation: &str,
        warehouse: Uuid,
    ) -> Result<bool, QueryError> {
        Ok(self
            .deps()
            .authorizer
            .holds(
                store,
                (claims.sub, claims.ws),
                relation,
                &compute(warehouse),
            )
            .await?)
    }

    /// The statement checked and rewritten for the engine, with the metric
    /// views it reads. Metric views are expanded first (phase 15), so what
    /// is checked and run reads only their sources, as the caller.
    async fn checked(
        &self,
        req: &ExecuteRequest,
    ) -> Result<(CheckedStatement, Vec<String>), DetailedError> {
        let defaults = Defaults {
            catalog: req.catalog.clone().filter(|c| !c.is_empty()),
            schema: req.schema.clone().filter(|s| !s.is_empty()),
        };
        let expanded = super::metric_views::expand(
            self.deps().control.as_ref(),
            &req.token,
            &req.statement,
            &defaults,
        )
        .await?;
        let checked = statement::check(&expanded.sql, &defaults, &req.parameters)
            .map_err(|e| QueryError::Invalid(e.to_string()))?;
        Ok((checked, expanded.views))
    }

    /// Accept one statement, start it, and wait up to wait_seconds.
    pub async fn execute(&self, req: ExecuteRequest) -> Result<StatementRecord, QueryError> {
        self.execute_detailed(req).await.map_err(|e| e.error)
    }

    /// execute, with the securables a refusal was about (G1): what the
    /// HTTP adapter answers as ErrorResponse.details.
    pub async fn execute_detailed(
        &self,
        req: ExecuteRequest,
    ) -> Result<StatementRecord, DetailedError> {
        let claims = &self.verify(&req.token)?;
        let store = self.deps().gate.store(claims)?;
        let (row_limit, wait) = limits(&req)?;
        let (checked, views) = self.checked(&req).await?;
        if !self
            .holds(store, claims, "can_use", req.warehouse_id)
            .await?
        {
            return Err(QueryError::PermissionDenied(NO_USE.into()).into());
        }
        let id = Uuid::new_v4();
        let session = self
            .deps()
            .control
            .warehouse_session(&req.token, req.warehouse_id, id)
            .await
            .map_err(QueryError::from)?;
        check_warehouse(&session.warehouse)?;
        let origin = Origin {
            account_id: claims.acc,
            workspace_id: claims.ws,
            author: claims.sub,
            principal: session.principal.clone(),
            warehouse_id: req.warehouse_id,
            warehouse_name: session.warehouse.name.clone(),
        };
        let what = Submitted {
            text: req.statement.clone(),
            kind: checked.kind.to_string(),
            tables: checked.tables.iter().cloned().chain(views).collect(),
        };
        let prepared = self.prepare(&req.token, checked).await?;
        let record = StatementRecord::accepted(id, origin, what, (self.deps().clock)());
        let run = EngineRun {
            sql: prepared.sql,
            catalogs: prepared.catalogs,
            foreign: prepared.foreign,
            catalog_token: String::new(),
            row_limit,
            threads: None,
            memory_gb: None,
        };
        let mut done = self.admit(record);
        let runner = Runner::new(self.inner.clone());
        tokio::spawn(runner.drive(id, req.token, session, run));
        if wait > 0 {
            let wait = Duration::from_secs(u64::from(wait));
            let _ = tokio::time::timeout(wait, done.wait_for(|finished| *finished)).await;
        }
        self.snapshot(id)
            .ok_or_else(|| QueryError::Unavailable("the statement was lost".into()).into())
    }

    /// The engine's SQL and catalogs: foreign tables checked, governed and
    /// attached when this gateway reads foreign catalogs (ADR-032).
    async fn prepare(
        &self,
        token: &str,
        checked: CheckedStatement,
    ) -> Result<Prepared, DetailedError> {
        match &self.federation {
            Some(f) => {
                f.prepare(self.deps().control.as_ref(), token, checked)
                    .await
            }
            None => Ok(Prepared {
                sql: checked.sql,
                catalogs: checked.catalogs.into_iter().collect(),
                foreign: vec![],
            }),
        }
    }

    /// Keep a new statement in memory (dropping expired ones) and report it.
    fn admit(&self, record: StatementRecord) -> watch::Receiver<bool> {
        let (done, receiver) = watch::channel(false);
        let entry = Entry {
            record: record.clone(),
            cancel: Cancel::default(),
            done,
        };
        let now = (self.deps().clock)();
        let ttl = i64::try_from(self.deps().ttl.as_millis()).unwrap_or(i64::MAX);
        let mut entries = self
            .inner
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries.retain(|_, e| e.record.finished_at.is_none_or(|f| now - f < ttl));
        entries.insert(record.id, entry);
        drop(entries);
        Runner::new(self.inner.clone()).report(&record);
        receiver
    }

    fn snapshot(&self, id: Uuid) -> Option<StatementRecord> {
        let entries = self
            .inner
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries.get(&id).map(|e| e.record.clone())
    }

    /// The statement from memory, else from the statement log (no rows), if
    /// it belongs to the token's account and workspace.
    async fn find(&self, claims: &DataClaims, id: Uuid) -> Result<StatementRecord, QueryError> {
        let record = match self.snapshot(id) {
            Some(r) => Some(r),
            None => self
                .deps()
                .log
                .find(id)
                .await
                .map_err(QueryError::Unavailable)?,
        };
        record
            .filter(|r| r.origin.workspace_id == claims.ws && r.origin.account_id == claims.acc)
            .ok_or_else(|| {
                QueryError::NotFound(format!("NOT_FOUND: statement {id} does not exist."))
            })
    }

    /// getStatement: CAN_USE on its warehouse; another's statement needs CAN_MONITOR.
    pub async fn get(&self, token: &str, id: Uuid) -> Result<StatementRecord, QueryError> {
        let claims = &self.verify(token)?;
        let store = self.deps().gate.store(claims)?;
        let record = self.find(claims, id).await?;
        let warehouse = record.origin.warehouse_id;
        if !self.holds(store, claims, "can_use", warehouse).await? {
            return Err(QueryError::PermissionDenied(NO_USE.into()));
        }
        if record.origin.author != claims.sub
            && !self.holds(store, claims, "can_monitor", warehouse).await?
        {
            return Err(QueryError::PermissionDenied(NO_MONITOR.into()));
        }
        Ok(record)
    }

    /// cancelStatement: CAN_USE; another's statement needs CAN_MANAGE.
    pub async fn cancel(&self, token: &str, id: Uuid) -> Result<StatementRecord, QueryError> {
        let claims = &self.verify(token)?;
        let store = self.deps().gate.store(claims)?;
        let record = self.find(claims, id).await?;
        let warehouse = record.origin.warehouse_id;
        if !self.holds(store, claims, "can_use", warehouse).await? {
            return Err(QueryError::PermissionDenied(NO_USE.into()));
        }
        if record.origin.author != claims.sub
            && !self.holds(store, claims, "can_manage", warehouse).await?
        {
            return Err(QueryError::PermissionDenied(NO_MANAGE.into()));
        }
        let runner = Runner::new(self.inner.clone());
        let now = (self.deps().clock)();
        runner.finish(id, |r| r.cancel(now)).await;
        Ok(self.snapshot(id).unwrap_or(record))
    }

    /// getStatementProfile: CAN_MONITOR on its warehouse, or its author.
    pub async fn profile(&self, token: &str, id: Uuid) -> Result<ProfileView, QueryError> {
        let claims = &self.verify(token)?;
        let store = self.deps().gate.store(claims)?;
        let record = self.find(claims, id).await?;
        let own = record.origin.author == claims.sub;
        if !own
            && !self
                .holds(store, claims, "can_monitor", record.origin.warehouse_id)
                .await?
        {
            return Err(QueryError::PermissionDenied(NO_MONITOR.into()));
        }
        Ok(ProfileView {
            statement_id: record.id,
            statement: record.text,
            operators: record.profile.map(|p| p.operators).unwrap_or_default(),
        })
    }
}

/// Only DuckDB SQL warehouses run here.
fn check_warehouse(w: &crate::ports::warehouse::Warehouse) -> Result<(), QueryError> {
    if w.kind != "sql_warehouse" {
        return Err(QueryError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: {} is a {}, not a SQL warehouse",
            w.name, w.kind
        )));
    }
    if w.engine != "duckdb" {
        return Err(QueryError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: {} runs {}; connect to it with its own engine's clients",
            w.name, w.engine
        )));
    }
    Ok(())
}
