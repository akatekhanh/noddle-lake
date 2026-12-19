//! What the statement and credential services need beyond the serving
//! ports: the control plane's gateway channel, the warehouse engine, the
//! data plane's statement log, and operational Postgres.

use crate::domain::credentials::Access;
use crate::domain::statements::{HistoryEntry, Rows, StatementRecord};
use lake_worker::ai_sql::AiDefaults;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;
use uuid::Uuid;

/// Why the control plane refused or failed a gateway call.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ControlError {
    #[error("{0}")]
    Unauthenticated(String),
    #[error("{0}")]
    PermissionDenied(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("control plane unavailable: {0}")]
    Unavailable(String),
}

/// A warehouse as the control plane knows it (M1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warehouse {
    pub id: Uuid,
    pub name: String,
    /// `sql_warehouse` or `job_pool`.
    pub kind: String,
    pub engine: String,
    /// compute.states; `starting` after the control plane started it.
    pub state: String,
    /// Worker limits of its size (compute.sizes), when it has one.
    pub threads: Option<u32>,
    pub memory_gb: Option<u32>,
}

/// One statement's session: who the token names, the warehouse, and a
/// short-lived catalog token acting for that principal (never logged).
#[derive(Clone, PartialEq, Eq)]
pub struct WarehouseSession {
    pub principal: String,
    pub warehouse: Warehouse,
    pub catalog_token: String,
}

impl std::fmt::Debug for WarehouseSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WarehouseSession")
            .field("principal", &self.principal)
            .field("warehouse", &self.warehouse)
            .finish_non_exhaustive()
    }
}

/// A database instance as the control plane knows it (M1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseSession {
    pub principal: String,
    pub instance_id: Uuid,
    /// The Postgres database, `db_<id>`.
    pub database: String,
    /// DatabaseInstance.state.
    pub state: String,
    pub capacity: String,
}

/// The control plane's gateway channel: authenticated with the gateway's
/// service credential, forwarding the caller's data token where it acts for
/// the caller.
#[async_trait::async_trait]
pub trait ControlPlane: Send + Sync {
    /// The warehouse (started when stopped) and a catalog token for the
    /// token's principal, after the control plane's own CAN_USE check.
    async fn warehouse_session(
        &self,
        data_token: &str,
        warehouse: Uuid,
        statement: Uuid,
    ) -> Result<WarehouseSession, ControlError>;
    /// The instance named `name` in the token's workspace.
    async fn database_session(
        &self,
        data_token: &str,
        name: &str,
    ) -> Result<DatabaseSession, ControlError>;
    /// Record M1 history entries (upserted by statement id).
    async fn report_history(&self, entries: &[HistoryEntry]) -> Result<(), ControlError>;
    /// Which of `tables` (`catalog.schema.table`) are in foreign catalogs
    /// (ADR-032), with their connections; a control plane without
    /// federation has none.
    async fn foreign_tables(
        &self,
        _data_token: &str,
        _tables: &[String],
    ) -> Result<super::foreign::ForeignReads, ControlError> {
        Ok(super::foreign::ForeignReads::default())
    }
    /// The token's workspace's AI function defaults (phase 14,
    /// AiFunctionSettings, M1); a control plane without them has none.
    async fn ai_function_settings(&self, _data_token: &str) -> Result<AiDefaults, ControlError> {
        Ok(AiDefaults::default())
    }
    /// Which of `tables` (`catalog.schema.table`) are metric views (phase
    /// 15), whether the token's principal may SELECT each and, only then,
    /// its definition (M1); a control plane without them has none.
    async fn metric_views(
        &self,
        _data_token: &str,
        _tables: &[String],
    ) -> Result<Vec<StatementMetricView>, ControlError> {
        Ok(vec![])
    }
}

/// A metric view a statement names, as the control plane answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementMetricView {
    /// `catalog.schema.name`, as asked.
    pub full_name: String,
    pub table_id: Uuid,
    /// Whether the token's principal may SELECT it.
    pub select: bool,
    /// The definition; None unless `select`.
    pub spec: Option<crate::domain::metric_view::MetricViewDef>,
}

/// What a statement that calls AI functions runs with (phase 14): the
/// caller's data token (never logged) and the workspace's defaults.
#[derive(Clone, PartialEq, Eq)]
pub struct AiSession {
    pub data_token: String,
    pub defaults: AiDefaults,
}

impl std::fmt::Debug for AiSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSession")
            .field("defaults", &self.defaults)
            .finish_non_exhaustive()
    }
}

/// Stops a running statement: set once, observed by the engine.
#[derive(Clone, Default)]
pub struct Cancel(Arc<(AtomicBool, Notify)>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.0.store(true, Ordering::SeqCst);
        self.0.1.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.0.load(Ordering::SeqCst)
    }

    /// Resolves once cancelled.
    pub async fn cancelled(&self) {
        while !self.is_cancelled() {
            let notified = self.0.1.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// One statement for the engine.
#[derive(Clone, PartialEq, Eq)]
pub struct EngineRun {
    pub sql: String,
    /// Catalogs to attach, each as `domain::statement::alias(name)`.
    pub catalogs: Vec<String>,
    /// Foreign catalogs to attach READ_ONLY under the same aliases
    /// (ADR-032); each carries its password, never printed.
    pub foreign: Vec<lake_worker::federation::ForeignAttach>,
    /// The caller's catalog token (never logged).
    pub catalog_token: String,
    pub row_limit: u32,
    pub threads: Option<u32>,
    pub memory_gb: Option<u32>,
}

impl std::fmt::Debug for EngineRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineRun")
            .field("catalogs", &self.catalogs)
            .field("foreign", &self.foreign)
            .field("row_limit", &self.row_limit)
            .finish_non_exhaustive()
    }
}

/// What a statement produced, with DuckDB's raw JSON profile.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineOutput {
    pub rows: Rows,
    pub profile: Option<Value>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EngineFailure {
    /// The catalog refused a table (no USE CATALOG / USE SCHEMA / SELECT, or
    /// a policy that is not inert for the caller).
    #[error("{0}")]
    PermissionDenied(String),
    /// The statement itself failed (unknown table, bad SQL, type error).
    #[error("{0}")]
    Query(String),
    #[error("cancelled")]
    Cancelled,
    #[error("warehouse engine unavailable: {0}")]
    Unavailable(String),
}

/// Runs one read-only statement as the catalog token's principal.
#[async_trait::async_trait]
pub trait WarehouseEngine: Send + Sync {
    async fn run(&self, run: EngineRun, cancel: Cancel) -> Result<EngineOutput, EngineFailure>;
    /// `run` with the AI functions (phase 14) calling the AI gateway as
    /// `ai`'s principal; an engine without them ignores `ai`.
    async fn run_with_ai(
        &self,
        run: EngineRun,
        _ai: Option<AiSession>,
        cancel: Cancel,
    ) -> Result<EngineOutput, EngineFailure> {
        self.run(run, cancel).await
    }
}

/// The data plane's copy of every statement (text and profile, M2).
#[async_trait::async_trait]
pub trait StatementLog: Send + Sync {
    /// Append a finished statement (rows are never logged).
    async fn append(&self, record: &StatementRecord) -> Result<(), String>;
    /// The latest logged record of a statement, if any.
    async fn find(&self, id: Uuid) -> Result<Option<StatementRecord>, String>;
}

/// One login to issue.
#[derive(Clone, PartialEq, Eq)]
pub struct LoginRequest {
    pub database: String,
    pub role: String,
    pub password: String,
    /// Unix seconds.
    pub valid_until: i64,
    pub access: Access,
    /// Connections the database accepts in total (capacity).
    pub database_connection_limit: i32,
}

impl std::fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginRequest")
            .field("database", &self.database)
            .field("role", &self.role)
            .field("valid_until", &self.valid_until)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IssueError {
    /// The gateway has no operational Postgres configured.
    #[error("this data plane issues no database credentials")]
    NotConfigured,
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Unavailable(String),
}

/// Operational Postgres, as the gateway's admin login reaches it.
#[async_trait::async_trait]
pub trait LoginIssuer: Send + Sync {
    /// Host and port apps connect to.
    fn endpoint(&self) -> Result<(String, u16), IssueError>;
    /// Host and port this gateway's own engine connects to (federated
    /// reads of instances' databases, ADR-032); apps' endpoint by default.
    fn engine_endpoint(&self) -> Result<(String, u16), IssueError> {
        self.endpoint()
    }
    /// Drop the database's expired roles, then create this one.
    async fn issue(&self, request: &LoginRequest) -> Result<(), IssueError>;
}
