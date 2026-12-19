//! The audit layer (P-AUDIT-01, business-spec audit): one middleware around
//! every route under `/api`, so a new operation cannot ship unaudited. It
//! records exactly one event per request - allowed, denied, unauthenticated,
//! invalid, or a path no operation serves - and awaits the insert before
//! the response leaves (a failed insert is logged, R-13).
//!
//! - action is the operationId and service its first openapi tag
//!   (OPERATION_SERVICES; both `unknown` when no operation serves the call);
//! - the caller comes from the auth extractors through `AuditSlot`; an
//!   unauthenticated call has no principal and no workspace and is recorded
//!   against the bootstrap account (phase 5: platform-plane calls too);
//! - the request body is kept only for AUDITED_BODIES (openapi
//!   x-audit-request-body), never a header but the user agent;
//! - source_address is the peer socket address; forwarded headers are
//!   never trusted.
//!
//! tests/contract_guards.rs keeps both tables equal to the contract.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};

use axum::Json;
use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, MatchedPath, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use uuid::Uuid;

use super::billing::{AUDITED_BODIES_BILLING, SERVICES_BILLING};
use super::dashboards::SERVICES_DASHBOARDS;
use super::evaluations::{AUDITED_BODIES_EVALUATIONS, SERVICES_EVALUATIONS};
use super::metric_views::{AUDITED_BODIES_METRIC_VIEWS, SERVICES_METRIC_VIEWS};
use super::phase9::{AUDITED_BODIES9, SERVICES9};
use super::phase11::{AUDITED_BODIES11, SERVICES11};
use super::qa_spaces::SERVICES_QA_SPACES;
use super::quality::{AUDITED_BODIES_QUALITY, SERVICES_QUALITY};
use super::search::SERVICES_SEARCH;
use super::signin::SERVICES_SIGNIN;
use super::{AppState, all_routes};
use crate::application::audit::AuditRecord;
use crate::domain::audit::{UNKNOWN, request_params, user_agent, with_support};
use lake_kernel::domain::Tenant;

/// Operations whose JSON request body the event keeps (openapi
/// `x-audit-request-body: true`).
pub const AUDITED_BODIES: &[&str] = &[
    "createCatalog",
    "updateCatalog",
    "updateTable",
    "updateBindings",
    "createSchema",
    "updatePermissions",
    "generateTemporaryTableCredentials",
    "updateJobPermissions",
    "createWorkspace",
    "updateWorkspaceMembers",
    "createGroup",
    "patchGroup",
    "createDataToken",
    "createMart",
    "setRowFilter",
    "setColumnMask",
    "createDatabaseInstance",
    "updateDatabaseInstancePermissions",
    "createSyncedTable",
    "createChangeFeed",
    "createCompute",
    "updateCompute",
    "updateComputePermissions",
    "createAccount",
    "updateAccount",
    "updateMetastore",
    "registerDataPlane",
    "updateDataPlaneAgents",
    "updateWorkflowPermissions",
    "createServingEndpoint",
    "updateServingEndpointConfig",
    "createVectorSearchEndpoint",
    "createVectorIndex",
    "createFeatureTable",
    "createOnlineTable",
    "createFeatureSpec",
    "updateAiFunctionSettings",
];

/// operationId -> its first openapi tag (the event's service).
pub const OPERATION_SERVICES: &[(&str, &str)] = &[
    ("getMetastoreSummary", "catalog"),
    ("listCatalogs", "catalog"),
    ("createCatalog", "catalog"),
    ("getCatalog", "catalog"),
    ("updateCatalog", "catalog"),
    ("deleteCatalog", "catalog"),
    ("getBindings", "catalog"),
    ("updateBindings", "catalog"),
    ("listSchemas", "catalog"),
    ("createSchema", "catalog"),
    ("listTables", "catalog"),
    ("getTable", "catalog"),
    ("updateTable", "catalog"),
    ("getSchema", "catalog"),
    ("getPermissions", "permissions"),
    ("updatePermissions", "permissions"),
    ("getEffectivePermissions", "permissions"),
    ("generateTemporaryTableCredentials", "credentials"),
    ("icebergGetConfig", "iceberg"),
    ("icebergListNamespaces", "iceberg"),
    ("icebergCreateNamespace", "iceberg"),
    ("icebergLoadNamespace", "iceberg"),
    ("icebergNamespaceExists", "iceberg"),
    ("icebergListTables", "iceberg"),
    ("icebergCreateTable", "iceberg"),
    ("icebergLoadTable", "iceberg"),
    ("icebergTableExists", "iceberg"),
    ("icebergCommitTable", "iceberg"),
    ("icebergDropTable", "iceberg"),
    ("icebergCommitTransaction", "iceberg"),
    ("listJobs", "jobs"),
    ("submitJob", "jobs"),
    ("getJob", "jobs"),
    ("cancelJob", "jobs"),
    ("getJobPermissions", "jobs"),
    ("updateJobPermissions", "jobs"),
    ("listWorkspaces", "workspaces"),
    ("createWorkspace", "workspaces"),
    ("getWorkspace", "workspaces"),
    ("listWorkspaceMembers", "workspaces"),
    ("updateWorkspaceMembers", "workspaces"),
    ("getCurrentPrincipal", "workspaces"),
    ("listAccountWorkspaces", "workspaces"),
    ("listAccountWorkspaceMembers", "workspaces"),
    ("getDataPlanes", "workspaces"),
    ("getAccountSummary", "workspaces"),
    ("listDataPlaneRegistrations", "workspaces"),
    ("registerDataPlane", "workspaces"),
    ("updateDataPlaneAgents", "workspaces"),
    ("listMetastores", "catalog"),
    ("getMetastore", "catalog"),
    ("updateMetastore", "catalog"),
    ("getPlatformPrincipal", "platform"),
    ("listAccounts", "platform"),
    ("createAccount", "platform"),
    ("getAccount", "platform"),
    ("updateAccount", "platform"),
    ("getDeploymentRecord", "platform"),
    ("reportDeploymentHealth", "platform"),
    ("listGroups", "identity"),
    ("createGroup", "identity"),
    ("getGroup", "identity"),
    ("patchGroup", "identity"),
    ("deleteGroup", "identity"),
    ("createDataToken", "serving"),
    ("listMarts", "serving"),
    ("createMart", "serving"),
    ("refreshMart", "serving"),
    ("getTablePolicies", "policies"),
    ("setRowFilter", "policies"),
    ("removeRowFilter", "policies"),
    ("setColumnMask", "policies"),
    ("removeColumnMask", "policies"),
    ("resolvePolicies", "policies"),
    ("listDatabaseInstances", "oltp"),
    ("createDatabaseInstance", "oltp"),
    ("getDatabaseInstance", "oltp"),
    ("deleteDatabaseInstance", "oltp"),
    ("getDatabaseInstancePermissions", "oltp"),
    ("updateDatabaseInstancePermissions", "oltp"),
    ("listSyncedTables", "oltp"),
    ("createSyncedTable", "oltp"),
    ("getSyncedTable", "oltp"),
    ("deleteSyncedTable", "oltp"),
    ("refreshSyncedTable", "oltp"),
    ("listChangeFeeds", "oltp"),
    ("createChangeFeed", "oltp"),
    ("getChangeFeed", "oltp"),
    ("deleteChangeFeed", "oltp"),
    ("refreshChangeFeed", "oltp"),
    ("listAuditEvents", "audit"),
    ("listWorkspaceAuditEvents", "audit"),
    ("listSystemTables", "system"),
    ("listEngines", "compute"),
    ("listComputes", "compute"),
    ("createCompute", "compute"),
    ("getCompute", "compute"),
    ("updateCompute", "compute"),
    ("deleteCompute", "compute"),
    ("getComputePermissions", "compute"),
    ("updateComputePermissions", "compute"),
    ("startCompute", "compute"),
    ("stopCompute", "compute"),
    ("getComputeConnection", "compute"),
    ("rotateComputeSecret", "compute"),
    ("getComputeHealth", "insights"),
    ("listQueryHistory", "insights"),
    ("setDatabaseInstanceState", "oltp"),
    ("listDatabaseBackups", "oltp"),
    ("createDatabaseBackup", "oltp"),
    ("listWorkflows", "workflows"),
    ("createWorkflow", "workflows"),
    ("getWorkflow", "workflows"),
    ("updateWorkflow", "workflows"),
    ("deleteWorkflow", "workflows"),
    ("getWorkflowPermissions", "workflows"),
    ("updateWorkflowPermissions", "workflows"),
    ("setWorkflowPaused", "workflows"),
    ("listWorkflowRuns", "workflows"),
    ("runWorkflow", "workflows"),
    ("getWorkflowRun", "workflows"),
    ("cancelWorkflowRun", "workflows"),
    ("repairWorkflowRun", "workflows"),
    ("listServingEndpoints", "ai"),
    ("createServingEndpoint", "ai"),
    ("getServingEndpoint", "ai"),
    ("updateServingEndpointConfig", "ai"),
    ("deleteServingEndpoint", "ai"),
    ("getServingEndpointUsage", "ai"),
    ("listVectorSearchEndpoints", "ai"),
    ("createVectorSearchEndpoint", "ai"),
    ("deleteVectorSearchEndpoint", "ai"),
    ("listVectorIndexes", "ai"),
    ("createVectorIndex", "ai"),
    ("getVectorIndex", "ai"),
    ("deleteVectorIndex", "ai"),
    ("syncVectorIndex", "ai"),
    ("listFeatureTables", "ai"),
    ("createFeatureTable", "ai"),
    ("listOnlineTables", "ai"),
    ("createOnlineTable", "ai"),
    ("listFeatureSpecs", "ai"),
    ("createFeatureSpec", "ai"),
    ("getFeatureSpec", "ai"),
    ("getAiFunctionSettings", "ai"),
    ("updateAiFunctionSettings", "ai"),
];

/// A marked body larger than this is refused (axum's default JSON limit).
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// Error bodies are small JSON documents; larger ones are not parsed.
const MAX_ERROR_BYTES: usize = 1024 * 1024;

/// Who called, as the auth extractor resolved it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditCaller {
    pub principal: String,
    pub tenant: Tenant,
    pub internal: bool,
    pub job: Option<Uuid>,
    /// The support access grant the call was made under (`devsupport:`).
    pub support_access: Option<Uuid>,
}

/// Request extension the audit layer reads after the handler: the auth
/// extractor of the route fills it once it has resolved the caller.
#[derive(Clone, Default)]
pub struct AuditSlot(Arc<Mutex<Option<AuditCaller>>>);

impl AuditSlot {
    pub fn fill(&self, caller: AuditCaller) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(caller);
    }

    fn take(&self) -> Option<AuditCaller> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Every operation whose request body is audited (phase 9 included).
pub fn audited_bodies() -> impl Iterator<Item = &'static &'static str> {
    AUDITED_BODIES
        .iter()
        .chain(AUDITED_BODIES9)
        .chain(AUDITED_BODIES11)
        .chain(AUDITED_BODIES_BILLING)
        .chain(AUDITED_BODIES_METRIC_VIEWS)
        .chain(AUDITED_BODIES_QUALITY)
        .chain(AUDITED_BODIES_EVALUATIONS)
}

/// operationId -> first tag of every operation (phase 9 included).
pub fn operation_services() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    OPERATION_SERVICES
        .iter()
        .chain(SERVICES9)
        .chain(SERVICES11)
        .chain(SERVICES_BILLING)
        .chain(SERVICES_SIGNIN)
        .chain(SERVICES_SEARCH)
        .chain(SERVICES_DASHBOARDS)
        .chain(SERVICES_QA_SPACES)
        .chain(SERVICES_QUALITY)
        .chain(SERVICES_EVALUATIONS)
        .chain(SERVICES_METRIC_VIEWS)
}

/// The operation a matched route and method serve (the admission gate).
pub(super) fn operation_at(matched: Option<&MatchedPath>, method: &Method) -> Option<&'static str> {
    operation_of(matched, method)
}

/// The service (first tag) of an operation.
pub fn service_of(operation: &str) -> Option<&'static str> {
    operation_services()
        .find(|(op, _)| *op == operation)
        .map(|(_, tag)| *tag)
}

/// The operation a matched route and method serve; HEAD falls back to GET
/// as axum serves it.
fn operation_of(matched: Option<&MatchedPath>, method: &Method) -> Option<&'static str> {
    let path = matched?.as_str().strip_prefix("/api")?;
    let method = method.as_str().to_ascii_lowercase();
    let find = |m: &str| {
        all_routes()
            .find(|r| r.path == path && r.method == m)
            .map(|r| r.operation)
    };
    find(&method).or_else(|| (method == "head").then(|| find("get")).flatten())
}

/// What the layer knows of a call before the handler runs.
struct Call {
    operation: Option<&'static str>,
    method: String,
    path: String,
    source_address: Option<String>,
    user_agent: Option<String>,
    request_params: Option<Value>,
}

fn describe(req: &Request) -> Call {
    let operation = operation_of(req.extensions().get::<MatchedPath>(), req.method());
    Call {
        operation,
        method: req.method().as_str().to_string(),
        path: req.uri().path().to_string(),
        source_address: req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.to_string()),
        user_agent: req
            .headers()
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map(user_agent),
        request_params: None,
    }
}

fn too_large() -> Response {
    let body = json!({
        "error_code": "INVALID_PARAMETER_VALUE",
        "message": "INVALID_PARAMETER_VALUE: the request body is unreadable or larger than 2 MiB",
    });
    (StatusCode::PAYLOAD_TOO_LARGE, Json(body)).into_response()
}

/// Read a marked operation's body for the event and hand the request on
/// with the same bytes.
async fn capture(req: Request, call: &mut Call) -> Result<Request, Response> {
    let (parts, body) = req.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_BODY_BYTES).await else {
        call.request_params = Some(json!({ "truncated": true }));
        return Err(too_large());
    };
    call.request_params = request_params(&bytes);
    Ok(Request::from_parts(parts, Body::from(bytes)))
}

/// The error code of an error response: UC ErrorResponse error_code,
/// Iceberg error.type, or SCIM scimType.
fn code_of(body: &Value) -> Option<String> {
    body.get("error_code")
        .and_then(Value::as_str)
        .or_else(|| body.get("error")?.get("type")?.as_str())
        .or_else(|| body.get("scimType").and_then(Value::as_str))
        .map(String::from)
}

async fn error_code(response: Response) -> (Response, Option<String>) {
    if response.status().as_u16() < 400 {
        return (response, None);
    }
    let (parts, body) = response.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_ERROR_BYTES).await else {
        return (Response::from_parts(parts, Body::empty()), None);
    };
    let code = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| code_of(&v));
    (Response::from_parts(parts, Body::from(bytes)), code)
}

fn record_of(
    call: Call,
    home: Uuid,
    caller: Option<AuditCaller>,
    status: StatusCode,
    error_code: Option<String>,
) -> AuditRecord {
    let (service, action) = match call.operation {
        Some(op) => (service_of(op).unwrap_or(UNKNOWN), op),
        None => (UNKNOWN, UNKNOWN),
    };
    let request_params = with_support(
        call.request_params,
        caller.as_ref().and_then(|c| c.support_access),
    );
    AuditRecord {
        account_id: caller.as_ref().map_or(home, |c| c.tenant.account_id),
        workspace_id: caller.as_ref().map(|c| c.tenant.workspace_id),
        internal: caller.as_ref().is_some_and(|c| c.internal),
        job_id: caller.as_ref().and_then(|c| c.job),
        principal: caller.map(|c| c.principal),
        source_address: call.source_address,
        user_agent: call.user_agent,
        service: service.to_string(),
        action: action.to_string(),
        method: call.method,
        path: call.path,
        status_code: i32::from(status.as_u16()),
        error_code,
        request_params,
    }
}

/// Every API call is a request under `/api`.
fn is_api(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// The middleware (axum::middleware::from_fn_with_state).
pub async fn audit(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !is_api(req.uri().path()) {
        return next.run(req).await;
    }
    let mut call = describe(&req);
    // A call with no caller is recorded against the bootstrap account.
    let home = state.services.tenancy.bootstrap().account_id;
    let keeps_body = call
        .operation
        .is_some_and(|op| audited_bodies().any(|b| *b == op));
    let mut req = req;
    if keeps_body {
        req = match capture(req, &mut call).await {
            Ok(req) => req,
            Err(refused) => {
                let record = record_of(call, home, None, refused.status(), None);
                state.services.audit.record(record).await;
                return refused;
            }
        };
    }
    let slot = AuditSlot::default();
    req.extensions_mut().insert(slot.clone());
    let response = next.run(req).await;
    let status = response.status();
    let (response, code) = error_code(response).await;
    let record = record_of(call, home, slot.take(), status, code);
    state.services.audit.record(record).await;
    response
}

/// The answer to a path no operation serves (still audited, as `unknown`).
pub async fn no_route() -> Response {
    let body = json!({
        "error_code": "NOT_FOUND",
        "message": "NOT_FOUND: no operation serves this path",
    });
    (StatusCode::NOT_FOUND, Json(body)).into_response()
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
