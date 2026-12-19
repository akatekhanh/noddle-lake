//! Support access on the account's own APIs (platform_operations
//! .support_access, AC-PLAT-02). A staff member holding SUPPORT (or
//! PLATFORM_ADMIN) presents a `devsupport:<staff>@<grant>` token; while the
//! grant is theirs, approved and unexpired, they call the account's
//! read-only operations as the principal `support:<staff>`:
//!
//! - `admit` resolves the token's grant on every call (nothing is cached,
//!   so a revoke or the expiry takes effect at once);
//! - `may_call` is the gate's rule: GET only, and only the operations in
//!   SUPPORT_READ_OPERATIONS - records, job and query metadata and system
//!   table listings, never table data, credentials or secrets;
//! - inside an admitted call the guard adds the grant's contextual tuples
//!   (lake_kernel `support_context`): ACCOUNT_ADMIN of the account and a
//!   MEMBER of the calling workspace, never written to the store;
//! - the audit layer records every call in the account's audit log as
//!   `support:<staff>` with `support_access_id` in its request params.

use uuid::Uuid;

use super::super::Core;
use super::staff::directory;
use super::support::SupportService;
use crate::domain::platform_ops::staff::StaffRole;
use crate::domain::platform_ops::support::SupportAccess;
use lake_kernel::application::{AppError, AppResult};

/// The account operations a support-access principal may call (all GET).
/// tests in adapters/http/gate.rs keep each one a GET route.
pub const SUPPORT_READ_OPERATIONS: &[&str] = &[
    // Records: workspaces, data planes, identities and permissions.
    "getCurrentPrincipal",
    "listWorkspaces",
    "getWorkspace",
    "listWorkspaceMembers",
    "listAccountWorkspaces",
    "listAccountWorkspaceMembers",
    "listWorkspaceAssignments",
    "getDataPlanes",
    "getAccountSummary",
    "listDataPlaneRegistrations",
    "listGroups",
    "getGroup",
    "listUsers",
    "getUser",
    "listServicePrincipals",
    "getServicePrincipal",
    "getObjectPermissions",
    "getObjectPermissionLevels",
    "listComputePolicies",
    // Job, workflow and query metadata.
    "listJobs",
    "getJob",
    "getJobPermissions",
    "listWorkflows",
    "getWorkflow",
    "getWorkflowPermissions",
    "listWorkflowRuns",
    "getWorkflowRun",
    // Dashboard definitions (M1; their rows never reach the control plane).
    "listDashboards",
    "getDashboard",
    // Q&A space definitions (M1; questions and answers stay in the data plane).
    "listQaSpaces",
    "getQaSpace",
    "listEngines",
    "listComputes",
    "getCompute",
    "getComputePermissions",
    "getComputeHealth",
    "listQueryHistory",
    "listDatabaseInstances",
    "getDatabaseInstance",
    "getDatabaseInstancePermissions",
    "listSyncedTables",
    "getSyncedTable",
    "listChangeFeeds",
    "getChangeFeed",
    "listDatabaseBackups",
    "listMarts",
    "listServingEndpoints",
    "getServingEndpoint",
    "getServingEndpointUsage",
    "listVectorSearchEndpoints",
    "listVectorIndexes",
    "getVectorIndex",
    "getAiFunctionSettings",
    // Audit, system tables (the listing) and the account's own billing area.
    "listAuditEvents",
    "listWorkspaceAuditEvents",
    "listSystemTables",
    "getAccountUsage",
    "listAccountSupportAccess",
    "getAccountClosure",
    "listActiveNotices",
];

fn denied(msg: &str) -> AppError {
    AppError::PermissionDenied(format!("PERMISSION_DENIED: {msg}"))
}

/// The gate's rule for a support-access principal: a read (GET or HEAD) of
/// an operation in SUPPORT_READ_OPERATIONS; every write is refused.
pub fn may_call(operation: Option<&str>, method: &str) -> AppResult<()> {
    let read = method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD");
    if !read {
        return Err(denied("support access is read-only."));
    }
    match operation {
        Some(op) if SUPPORT_READ_OPERATIONS.contains(&op) => Ok(()),
        Some(op) => Err(denied(&format!(
            "support access does not cover {op} (records, job and query metadata and system tables only, never table data)."
        ))),
        None => Err(denied(
            "support access covers the account's operations only.",
        )),
    }
}

/// The grant behind a `devsupport:` token.
pub(super) async fn admit(core: &Core, staff: &str, grant: &str) -> AppResult<SupportAccess> {
    let roles = directory(core).roles_of(staff);
    if !roles.iter().any(|r| r.satisfies(StaffRole::Support)) {
        return Err(denied(&format!(
            "{staff} does not hold the SUPPORT staff role."
        )));
    }
    let id = Uuid::parse_str(grant)
        .map_err(|_| AppError::Unauthenticated("invalid support access id in token".into()))?;
    let access = core
        .deps
        .platform
        .staff
        .support(id)
        .await?
        .ok_or_else(|| AppError::Unauthenticated("unknown support access in token".into()))?;
    if access.requested_by != staff {
        return Err(denied(
            "this support access was requested by another staff member.",
        ));
    }
    if !access.is_active(core.now()) {
        return Err(denied(&format!(
            "support access {} is {}, not approved and unexpired.",
            access.id,
            access.shown_state(core.now())
        )));
    }
    Ok(access)
}

impl SupportService {
    /// Resolve a `devsupport:<staff>@<grant>` token: the caller's own
    /// approved, unexpired grant, while they hold SUPPORT or PLATFORM_ADMIN.
    pub async fn admit(&self, staff: &str, grant: &str) -> AppResult<SupportAccess> {
        admit(self.core(), staff, grant).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_reads_are_gets_of_listed_operations() {
        assert!(may_call(Some("listJobs"), "GET").is_ok());
        assert!(may_call(Some("listJobs"), "HEAD").is_ok());
        assert!(may_call(Some("submitJob"), "POST").is_err());
        assert!(may_call(Some("listJobs"), "POST").is_err());
        assert!(may_call(Some("getStatement"), "GET").is_err());
        assert!(may_call(Some("generateTemporaryTableCredentials"), "GET").is_err());
        assert!(may_call(None, "GET").is_err());
    }
}
