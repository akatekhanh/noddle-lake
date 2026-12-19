//! What every admitted call ends with: tokens debited from the limits,
//! usage (counts only) reported to the control plane, the payload logged in
//! the data plane when the endpoint asks for it, and (phase 13) a row in the
//! endpoint's payload table and the gateway's span in its traces table.

use std::sync::Arc;

use serde_json::Value;
use uuid::Uuid;

use super::Clock;
use super::limiter::{Caller, Limiter};
use crate::domain::config::RateLimit;
use crate::domain::rows::{GatewaySpan, PayloadRow, TableKind, span_cells};
use crate::domain::usage::{self, TokenCounts};
use crate::ports::{
    ControlPlane, InferenceTarget, LakeRow, LakeRows, PayloadLog, PayloadRecord, UsageReport,
};

/// The bookkeeping of one call, built once it is admitted.
#[derive(Clone)]
pub(super) struct Finish {
    pub control: Arc<dyn ControlPlane>,
    pub payloads: Arc<dyn PayloadLog>,
    pub rows: Arc<dyn LakeRows>,
    pub limiter: Arc<Limiter>,
    pub clock: Clock,
    /// The caller's data token (the usage call acts for it).
    pub token: String,
    pub call: CallFacts,
}

/// The trace a call belongs to: its trace id, the gateway span's id and the
/// caller's span (from `traceparent`), if any.
#[derive(Clone, Debug)]
pub(super) struct TraceIds {
    pub trace_id: String,
    pub span_id: String,
    pub parent: Option<String>,
}

/// Who called what (no payload).
#[derive(Clone, Debug)]
pub(super) struct CallFacts {
    pub request_id: Uuid,
    pub account_id: Option<Uuid>,
    pub workspace_id: Uuid,
    pub endpoint: String,
    pub endpoint_id: Uuid,
    pub principal: String,
    pub groups: Vec<String>,
    pub limits: Vec<RateLimit>,
    pub usage_tracking: bool,
    pub payload_logging: bool,
    /// Epoch ms the call arrived.
    pub started: i64,
    /// The entity that answered (set once one is tried).
    pub served_entity: Option<String>,
    /// Entities tried first that failed over (phase 13).
    pub fallback_from: Vec<String>,
    pub provider_model: Option<String>,
    /// chat, text_completion or embeddings.
    pub operation: &'static str,
    /// none / passed / masked / blocked_input / blocked_output, when the
    /// endpoint has guardrails.
    pub guardrail: Option<String>,
    pub inference: Option<InferenceTarget>,
    pub trace: TraceIds,
}

impl CallFacts {
    /// Whether payloads are kept anywhere (payload log or payload table).
    pub fn captures(&self) -> bool {
        self.payload_logging
            || self
                .inference
                .as_ref()
                .is_some_and(|i| i.payload_table.is_some())
    }

    fn caller(&self) -> Caller<'_> {
        Caller {
            principal: &self.principal,
            groups: &self.groups,
        }
    }
}

impl Finish {
    /// A call refused before any provider answered: usage, and its rows.
    pub fn refused(&self, status: &str, request: Value) {
        self.report(status, TokenCounts::default());
        self.lake_rows(status, TokenCounts::default(), (request, Value::Null));
    }

    /// Debit, report and log a call the provider answered.
    pub async fn done(&self, status: &str, counts: TokenCounts, payload: (Value, Value)) {
        let now = (self.clock)();
        let c = &self.call;
        self.limiter
            .debit((c.endpoint_id, c.caller()), &c.limits, counts.total(), now);
        self.report(status, counts);
        self.lake_rows(status, counts, payload.clone());
        if !c.payload_logging {
            return;
        }
        let record = PayloadRecord {
            request_id: c.request_id,
            account_id: c.account_id,
            workspace_id: c.workspace_id,
            endpoint: c.endpoint.clone(),
            principal: c.principal.clone(),
            served_entity: c.served_entity.clone(),
            at: c.started,
            status: status.to_string(),
            status_code: usage::status_code(status),
            input_tokens: counts.input,
            output_tokens: counts.output,
            latency_ms: (now - c.started).max(0),
            request: payload.0,
            response: payload.1,
        };
        if let Err(e) = self.payloads.append(&record).await {
            tracing::warn!(endpoint = %c.endpoint, "payload log append failed: {e}");
        }
    }

    /// The payload row and the gateway's span, queued for the endpoint's
    /// inference tables (never waits; nothing when none is enabled).
    fn lake_rows(&self, status: &str, counts: TokenCounts, (request, response): (Value, Value)) {
        let c = &self.call;
        let Some(target) = &c.inference else {
            return;
        };
        let now = (self.clock)();
        let status_code = usage::status_code(status);
        if let Some(table) = &target.payload_table {
            let row = PayloadRow {
                request_id: c.request_id.to_string(),
                at_ms: c.started,
                endpoint: c.endpoint.clone(),
                served_entity: c.served_entity.clone(),
                fallback_from: c.fallback_from.clone(),
                principal: c.principal.clone(),
                status: status.to_string(),
                status_code,
                input_tokens: counts.input,
                output_tokens: counts.output,
                latency_ms: (now - c.started).max(0),
                guardrail: c.guardrail.clone(),
                request,
                response,
                trace_id: Some(c.trace.trace_id.clone()),
            };
            self.rows.push(LakeRow {
                table: table.clone(),
                kind: TableKind::Payload,
                token: target.catalog_token.clone(),
                cells: row.cells(),
            });
        }
        if let Some(table) = &target.traces_table {
            let span = GatewaySpan {
                trace_id: c.trace.trace_id.clone(),
                span_id: c.trace.span_id.clone(),
                parent_span_id: c.trace.parent.clone(),
                operation: c.operation,
                endpoint: c.endpoint.clone(),
                provider_model: c.provider_model.clone(),
                served_entity: c.served_entity.clone(),
                fallback_from: c.fallback_from.clone(),
                request_id: c.request_id.to_string(),
                status: status.to_string(),
                status_code,
                input_tokens: counts.input,
                output_tokens: counts.output,
                guardrail: c.guardrail.clone(),
                start_ms: c.started,
                end_ms: now,
            }
            .row();
            self.rows.push(LakeRow {
                table: table.clone(),
                kind: TableKind::Traces,
                token: target.catalog_token.clone(),
                cells: span_cells(&span, &c.endpoint, Some(&c.principal)),
            });
        }
    }

    /// Report usage in the background (never delays or fails the call).
    fn report(&self, status: &str, counts: TokenCounts) {
        let c = &self.call;
        if !c.usage_tracking {
            return;
        }
        let report = UsageReport {
            endpoint: c.endpoint.clone(),
            request_id: c.request_id,
            served_entity: c.served_entity.clone(),
            at: c.started,
            input_tokens: counts.input,
            output_tokens: counts.output,
            latency_ms: ((self.clock)() - c.started).max(0),
            status: status.to_string(),
        };
        let control = self.control.clone();
        let token = self.token.clone();
        tokio::spawn(async move {
            if let Err(e) = control.report_usage(&token, &report).await {
                tracing::warn!(endpoint = %report.endpoint, "usage report failed: {e}");
            }
        });
    }
}
