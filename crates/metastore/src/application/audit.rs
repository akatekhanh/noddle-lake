//! The audit log (business-spec audit, P-AUDIT-01): recording one event per
//! API call for the HTTP edge, and the two listings (AC-AUDIT-03).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::{Core, workspaces};
use crate::domain::{AuditEvent, AuditKey, AuditQuery, Outcome};
use lake_kernel::application::PageRequest;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// Server maximum page size of the audit listings.
pub const MAX_EVENTS: usize = 1000;

/// What the HTTP edge saw of one call; the service stamps id and time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuditRecord {
    pub account_id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub principal: Option<String>,
    pub internal: bool,
    pub job_id: Option<Uuid>,
    pub source_address: Option<String>,
    pub user_agent: Option<String>,
    pub service: String,
    pub action: String,
    pub method: String,
    pub path: String,
    pub status_code: i32,
    pub error_code: Option<String>,
    pub request_params: Option<Value>,
}

/// The filters and page of listAuditEvents / listWorkspaceAuditEvents.
#[derive(Clone, Debug, Default)]
pub struct ListAuditEvents {
    pub principal: Option<String>,
    pub action: Option<String>,
    pub outcome: Option<String>,
    /// Epoch ms, inclusive.
    pub start_time: Option<i64>,
    /// Epoch ms, exclusive.
    pub end_time: Option<i64>,
    /// listAuditEvents only.
    pub workspace_id: Option<String>,
    pub page: PageRequest,
}

/// Audit inserts that failed (R-13): logged and counted, the response
/// still goes out.
static FAILED_WRITES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct AuditService {
    core: Arc<Core>,
}

fn millis(raw: Option<i64>, name: &str) -> AppResult<Option<DateTime<Utc>>> {
    raw.map(|ms| {
        DateTime::from_timestamp_millis(ms).ok_or_else(|| {
            AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: {name} is not a valid epoch ms"
            ))
        })
    })
    .transpose()
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.is_empty())
}

fn page_size(max_results: Option<i64>) -> AppResult<usize> {
    match max_results {
        None | Some(0) => Ok(MAX_EVENTS),
        Some(n) if n < 0 => Err(AppError::invalid(
            "INVALID_PARAMETER_VALUE: max_results must not be negative",
        )),
        Some(n) => Ok(usize::try_from(n).unwrap_or(MAX_EVENTS).min(MAX_EVENTS)),
    }
}

fn after(token: Option<&str>) -> AppResult<Option<AuditKey>> {
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let raw = URL_SAFE_NO_PAD
        .decode(token)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| AppError::invalid("INVALID_PARAMETER_VALUE: malformed page_token"))?;
    Ok(Some(AuditKey::decode(&raw)?))
}

/// The query a listing asks for, for one page (`limit` + 1 to see whether
/// another page follows).
fn query(req: ListAuditEvents, workspace_id: Option<Uuid>) -> AppResult<(AuditQuery, usize)> {
    let limit = page_size(req.page.max_results)?;
    let outcome = non_empty(req.outcome)
        .map(|o| Outcome::parse(&o))
        .transpose()?;
    let q = AuditQuery {
        workspace_id,
        principal: non_empty(req.principal),
        action: non_empty(req.action),
        outcome,
        start: millis(req.start_time, "start_time")?,
        end: millis(req.end_time, "end_time")?,
        after: after(req.page.page_token.as_deref())?,
        limit: limit + 1,
    };
    Ok((q, limit))
}

impl AuditService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        AuditService { core }
    }

    /// Append the event of one call. A failed insert is logged and counted
    /// and never fails the call (R-13).
    pub async fn record(&self, r: AuditRecord) {
        let event = AuditEvent {
            event_id: self.core.new_id(),
            event_time: self.core.now(),
            account_id: r.account_id,
            workspace_id: r.workspace_id,
            principal: r.principal,
            internal: r.internal,
            job_id: r.job_id,
            source_address: r.source_address,
            user_agent: r.user_agent,
            service: r.service,
            action: r.action,
            method: r.method,
            path: r.path,
            status_code: r.status_code,
            error_code: r.error_code,
            request_params: r.request_params,
        };
        if let Err(e) = self.core.deps.audit.record(&event).await {
            let failed = FAILED_WRITES.fetch_add(1, Ordering::Relaxed) + 1;
            tracing::error!(error = %e, action = %event.action, failed, "audit event lost (R-13)");
        }
    }

    /// listAuditEvents: every event of the account; ACCOUNT_ADMIN only.
    pub async fn list(
        &self,
        p: &Principal,
        req: ListAuditEvents,
    ) -> AppResult<(Vec<AuditEvent>, Option<String>)> {
        let g = self.core.guard("listAuditEvents", p).await?;
        let workspace = match non_empty(req.workspace_id.clone()) {
            Some(raw) => Some(Uuid::parse_str(&raw).map_err(|_| {
                AppError::invalid("INVALID_PARAMETER_VALUE: workspace_id must be a UUID")
            })?),
            None => None,
        };
        let (q, limit) = query(req, workspace)?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        self.page(p, q, limit).await
    }

    /// listWorkspaceAuditEvents: the events whose calling workspace is this
    /// one; its WORKSPACE_ADMINs only.
    pub async fn list_workspace(
        &self,
        p: &Principal,
        id: &str,
        req: ListAuditEvents,
    ) -> AppResult<(Vec<AuditEvent>, Option<String>)> {
        let g = self.core.guard("listWorkspaceAuditEvents", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ws = workspaces::load(uow.as_mut(), id).await?;
        drop(uow);
        g.check(
            "check workspace WORKSPACE_ADMIN",
            AuthzKind::Workspace,
            ws.id,
        )
        .await?;
        let (q, limit) = query(req, Some(ws.id))?;
        self.page(p, q, limit).await
    }

    async fn page(
        &self,
        p: &Principal,
        q: AuditQuery,
        limit: usize,
    ) -> AppResult<(Vec<AuditEvent>, Option<String>)> {
        let mut events = self.core.deps.audit.list(p.tenant.account_id, &q).await?;
        if events.len() <= limit {
            return Ok((events, None));
        }
        events.truncate(limit);
        let next = events
            .last()
            .map(|e| URL_SAFE_NO_PAD.encode(AuditKey::of(e).encode()));
        Ok((events, next))
    }
}
