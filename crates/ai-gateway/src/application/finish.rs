//! What every admitted call ends with: tokens debited from the limits,
//! usage (counts only) reported to the control plane, and the payload
//! logged in the data plane when the endpoint asks for it.

use std::sync::Arc;

use serde_json::Value;
use uuid::Uuid;

use super::Clock;
use super::limiter::Limiter;
use crate::domain::config::RateLimit;
use crate::domain::usage::{self, TokenCounts};
use crate::ports::{ControlPlane, PayloadLog, PayloadRecord, UsageReport};

/// The bookkeeping of one call, built once it is admitted.
#[derive(Clone)]
pub(super) struct Finish {
    pub control: Arc<dyn ControlPlane>,
    pub payloads: Arc<dyn PayloadLog>,
    pub limiter: Arc<Limiter>,
    pub clock: Clock,
    /// The caller's data token (the usage call acts for it).
    pub token: String,
    pub call: CallFacts,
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
    pub served_entity: Option<String>,
    pub limits: Vec<RateLimit>,
    pub usage_tracking: bool,
    pub payload_logging: bool,
    /// Epoch ms the call arrived.
    pub started: i64,
}

impl Finish {
    /// Usage of a call refused before any provider was called.
    pub fn refused(&self, status: &str) {
        self.report(status, TokenCounts::default());
    }

    /// Debit, report and log a call the provider answered.
    pub async fn done(&self, status: &str, counts: TokenCounts, payload: (Value, Value)) {
        let now = (self.clock)();
        let c = &self.call;
        self.limiter.debit(
            (c.endpoint_id, &c.principal),
            &c.limits,
            counts.total(),
            now,
        );
        self.report(status, counts);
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
