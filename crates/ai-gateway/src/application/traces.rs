//! Traces of serving endpoints (phase 13, business-spec ai.ai_gateway):
//!
//! - export: OTLP/HTTP JSON spans sent with the caller's data token; the
//!   control plane's endpoint session checks CAN_QUERY (checked here with
//!   OpenFGA too) and names the endpoint's traces table, which the spans
//!   are queued for, linked to the endpoint and the caller;
//! - list and get: read the traces table through the catalog with DuckDB
//!   as the caller (a catalog token from the trace session, after CAN_VIEW;
//!   SELECT checked here with OpenFGA and again by the catalog).
//!
//! Spans never reach the control plane.

use std::sync::Arc;

use super::Clock;
use crate::domain::AiError;
use crate::domain::otlp::parse_export;
use crate::domain::rows::{TableKind, span_cells};
use crate::domain::traces::{
    DEFAULT_TRACES, DEFAULT_WINDOW_MS, MAX_SPANS_READ, MAX_TRACES, TraceSpan, TraceSummary,
    list_sql, span, spans_sql, summary, table_ref,
};
use crate::ports::{
    Authorizer, Cancel, ControlPlane, EngineRun, LakeRow, LakeRows, TraceSession, WarehouseEngine,
};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::ports::warehouse::EngineFailure;

const NO_QUERY: &str = "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint.";
const NO_TRACES: &str =
    "FAILED_PRECONDITION: this serving endpoint has no traces table; enable its inference table.";
const NOT_OTLP: &str =
    "INVALID_PARAMETER_VALUE: the body must be an OTLP/HTTP JSON ExportTraceServiceRequest";

/// What the trace service is built from.
#[derive(Clone)]
pub struct TraceDeps {
    pub gate: TokenGate,
    pub authorizer: Arc<dyn Authorizer>,
    pub control: Arc<dyn ControlPlane>,
    pub engine: Arc<dyn WarehouseEngine>,
    pub rows: Arc<dyn LakeRows>,
    pub clock: Clock,
}

/// listServingEndpointTraces, as received. `token` is the data token.
#[derive(Clone, Debug, Default)]
pub struct TraceQuery {
    pub token: String,
    pub endpoint: String,
    /// Epoch milliseconds.
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub max_results: Option<u32>,
    pub errors_only: bool,
}

/// Serves trace exports and reads.
pub struct TraceService {
    deps: TraceDeps,
}

fn engine_error(e: EngineFailure, table: &str) -> AiError {
    match e {
        EngineFailure::PermissionDenied(_) => AiError::PermissionDenied(format!(
            "PERMISSION_DENIED: you do not have SELECT on table {table}."
        )),
        EngineFailure::Query(m) => AiError::Unavailable(format!("traces query failed: {m}")),
        other => AiError::Unavailable(other.to_string()),
    }
}

impl TraceService {
    pub fn new(deps: TraceDeps) -> Self {
        Self { deps }
    }

    /// Queue an export's spans for the endpoint's traces table; the number
    /// of spans rejected (malformed or past the per-export cap).
    pub async fn export(
        &self,
        token: &str,
        endpoint: &str,
        body: &serde_json::Value,
    ) -> Result<usize, AiError> {
        let d = &self.deps;
        let claims = d.gate.verify(token, (d.clock)() / 1000)?;
        let store = d.gate.store(&claims)?;
        let session = d.control.endpoint_session(token, endpoint).await?;
        let object = format!("serving_endpoint:{}", session.endpoint_id);
        let allowed = d
            .authorizer
            .holds(store, (claims.sub, claims.ws), "can_query", &object)
            .await
            .map_err(|e| AiError::Unavailable(e.to_string()))?;
        if !allowed {
            return Err(AiError::PermissionDenied(NO_QUERY.into()));
        }
        let target = session.inference.as_ref();
        let (Some(table), Some(target)) = (target.and_then(|t| t.traces_table.clone()), target)
        else {
            return Err(AiError::FailedPrecondition(NO_TRACES.into()));
        };
        let export = parse_export(body).ok_or_else(|| AiError::Invalid(NOT_OTLP.into()))?;
        for s in &export.spans {
            d.rows.push(LakeRow {
                table: table.clone(),
                kind: TableKind::Traces,
                token: target.catalog_token.clone(),
                cells: span_cells(s, &session.name, Some(&session.principal)),
            });
        }
        Ok(export.rejected)
    }

    /// Recent traces of the endpoint, newest first.
    pub async fn list(&self, q: TraceQuery) -> Result<Vec<TraceSummary>, AiError> {
        let limit = q.max_results.unwrap_or(DEFAULT_TRACES);
        if limit == 0 || limit > MAX_TRACES {
            return Err(AiError::Invalid(format!(
                "INVALID_PARAMETER_VALUE: max_results is 1 to {MAX_TRACES}"
            )));
        }
        let now = (self.deps.clock)();
        let end = q.end_time.unwrap_or(now);
        let start = q.start_time.unwrap_or(end - DEFAULT_WINDOW_MS);
        if start >= end {
            return Err(AiError::Invalid(
                "INVALID_PARAMETER_VALUE: start_time is before end_time".into(),
            ));
        }
        let session = self.session(&q.token, &q.endpoint).await?;
        let (table, _) = table_ref(&session.traces_table)?;
        let window = (start.saturating_mul(1_000), end.saturating_mul(1_000));
        let sql = list_sql(&table, window, limit, q.errors_only);
        let rows = self.run(&session, sql, limit).await?;
        Ok(rows.iter().filter_map(|r| summary(r)).collect())
    }

    /// Every span of one trace of the endpoint.
    pub async fn get(
        &self,
        token: &str,
        endpoint: &str,
        trace: &str,
    ) -> Result<Vec<TraceSpan>, AiError> {
        let session = self.session(token, endpoint).await?;
        let (table, _) = table_ref(&session.traces_table)?;
        let sql = spans_sql(&table, trace)?;
        let rows = self.run(&session, sql, MAX_SPANS_READ).await?;
        let spans: Vec<TraceSpan> = rows.iter().filter_map(|r| span(r)).collect();
        if spans.is_empty() {
            return Err(AiError::NotFound(format!(
                "NOT_FOUND: trace {trace} of serving endpoint {endpoint} does not exist."
            )));
        }
        Ok(spans)
    }

    /// The traces table for the token's caller, after SELECT on it.
    async fn session(&self, token: &str, endpoint: &str) -> Result<TraceSession, AiError> {
        let d = &self.deps;
        let claims = d.gate.verify(token, (d.clock)() / 1000)?;
        let store = d.gate.store(&claims)?;
        let session = d.control.trace_session(token, endpoint).await?;
        let object = format!("table:{}", session.traces_table_id);
        let allowed = d
            .authorizer
            .holds(store, (claims.sub, claims.ws), "can_select", &object)
            .await
            .map_err(|e| AiError::Unavailable(e.to_string()))?;
        if !allowed {
            return Err(AiError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have SELECT on table {}.",
                session.traces_table
            )));
        }
        Ok(session)
    }

    async fn run(
        &self,
        session: &TraceSession,
        sql: String,
        limit: u32,
    ) -> Result<Vec<Vec<serde_json::Value>>, AiError> {
        let (_, catalog) = table_ref(&session.traces_table)?;
        let run = EngineRun {
            sql,
            catalogs: vec![catalog],
            foreign: vec![],
            catalog_token: session.catalog_token.clone(),
            row_limit: limit,
            threads: None,
            memory_gb: None,
        };
        let out = self
            .deps
            .engine
            .run(run, Cancel::default())
            .await
            .map_err(|e| engine_error(e, &session.traces_table))?;
        Ok(out.rows.rows)
    }
}
