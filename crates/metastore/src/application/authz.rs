//! Declared authorization (P-AUTHZ-02) of the operations this crate serves
//! itself; the catalog's live in lake-catalog's access module. The kernel
//! guard enforces them; tests/contract_guards.rs compares every table with
//! `x-authz` in contracts/openapi.yaml and the recording tests prove each
//! declared check is actually made.

use lake_catalog::application::access;
use lake_kernel::application::authz::OperationChecks;
use lake_kernel::application::{AppResult, Declaration};
use lake_kernel::domain::AuthzKind;

use crate::domain::ai::{ServingLevel, VectorLevel};
use crate::domain::compute::ComputeLevel;
use crate::domain::{AclLevel, InstanceLevel};

/// operationId -> x-authz of every operation outside the catalog, one
/// string per check (grammar in openapi.yaml).
pub const OPERATION_CHECKS: OperationChecks = &[
    ("listJobs", &["filter job CAN_VIEW"]),
    ("submitJob", &["authenticated"]),
    ("getJob", &["check job CAN_VIEW"]),
    ("cancelJob", &["check job CAN_MANAGE_RUN"]),
    ("getJobPermissions", &["check job CAN_MANAGE"]),
    ("updateJobPermissions", &["check job CAN_MANAGE"]),
    ("listWorkspaces", &["filter workspace MEMBER"]),
    ("createWorkspace", &["check account ACCOUNT_ADMIN"]),
    ("getWorkspace", &["check workspace MEMBER"]),
    ("listWorkspaceMembers", &["check workspace MEMBER"]),
    (
        "updateWorkspaceMembers",
        &["check workspace WORKSPACE_ADMIN"],
    ),
    ("listGroups", &["authenticated"]),
    ("createGroup", &["check account ACCOUNT_ADMIN"]),
    ("getGroup", &["authenticated"]),
    ("patchGroup", &["check account ACCOUNT_ADMIN"]),
    ("deleteGroup", &["check account ACCOUNT_ADMIN"]),
    ("createDataToken", &["check workspace MEMBER"]),
    ("listMarts", &["filter table SELECT"]),
    ("createMart", &["check table MANAGE"]),
    ("refreshMart", &["check table MANAGE"]),
    (
        "listDatabaseInstances",
        &["filter database_instance CAN_USE"],
    ),
    ("createDatabaseInstance", &["check workspace MEMBER"]),
    ("getDatabaseInstance", &["check database_instance CAN_USE"]),
    (
        "deleteDatabaseInstance",
        &["check database_instance IS_OWNER"],
    ),
    (
        "getDatabaseInstancePermissions",
        &["check database_instance CAN_MANAGE"],
    ),
    (
        "updateDatabaseInstancePermissions",
        &["check database_instance CAN_MANAGE"],
    ),
    ("listSyncedTables", &["check database_instance CAN_USE"]),
    (
        "createSyncedTable",
        &["check table MANAGE", "check database_instance CAN_MANAGE"],
    ),
    ("getSyncedTable", &["check database_instance CAN_USE"]),
    ("deleteSyncedTable", &["check database_instance CAN_MANAGE"]),
    (
        "refreshSyncedTable",
        &["check database_instance CAN_MANAGE"],
    ),
    ("listChangeFeeds", &["check database_instance CAN_USE"]),
    (
        "createChangeFeed",
        &["check database_instance CAN_MANAGE", "check table MODIFY"],
    ),
    ("getChangeFeed", &["check database_instance CAN_USE"]),
    ("deleteChangeFeed", &["check database_instance CAN_MANAGE"]),
    ("refreshChangeFeed", &["check database_instance CAN_MANAGE"]),
    ("getCurrentPrincipal", &["authenticated"]),
    ("listAccountWorkspaces", &["check account ACCOUNT_ADMIN"]),
    (
        "listAccountWorkspaceMembers",
        &["check account ACCOUNT_ADMIN"],
    ),
    ("getDataPlanes", &["check account ACCOUNT_ADMIN"]),
    ("listAuditEvents", &["check account ACCOUNT_ADMIN"]),
    (
        "listWorkspaceAuditEvents",
        &["check workspace WORKSPACE_ADMIN"],
    ),
    ("listSystemTables", &["check account ACCOUNT_ADMIN"]),
    ("listMetastores", &["check account ACCOUNT_ADMIN"]),
    ("getMetastore", &["check account ACCOUNT_ADMIN"]),
    ("updateMetastore", &["check account ACCOUNT_ADMIN"]),
    ("getAccountSummary", &["check account ACCOUNT_ADMIN"]),
    (
        "listDataPlaneRegistrations",
        &["check account ACCOUNT_ADMIN"],
    ),
    ("registerDataPlane", &["check account ACCOUNT_ADMIN"]),
    ("updateDataPlaneAgents", &["check account ACCOUNT_ADMIN"]),
    ("listEngines", &["check workspace MEMBER"]),
    ("listComputes", &["check workspace MEMBER"]),
    ("createCompute", &["check workspace MEMBER"]),
    ("getCompute", &["check compute CAN_USE"]),
    ("updateCompute", &["check compute CAN_MANAGE"]),
    ("deleteCompute", &["check compute IS_OWNER"]),
    ("getComputePermissions", &["check compute CAN_MANAGE"]),
    ("updateComputePermissions", &["check compute CAN_MANAGE"]),
    ("startCompute", &["check compute CAN_MANAGE"]),
    ("stopCompute", &["check compute CAN_MANAGE"]),
    ("getComputeConnection", &["check compute CAN_MANAGE"]),
    ("rotateComputeSecret", &["check compute IS_OWNER"]),
    ("getComputeHealth", &["check compute CAN_MONITOR"]),
    (
        "listQueryHistory",
        &["check workspace MEMBER", "filter compute CAN_MONITOR"],
    ),
    (
        "setDatabaseInstanceState",
        &["check database_instance CAN_MANAGE"],
    ),
    ("listDatabaseBackups", &["check database_instance CAN_USE"]),
    (
        "createDatabaseBackup",
        &["check database_instance CAN_MANAGE"],
    ),
    ("listWorkflows", &["check workspace MEMBER"]),
    ("createWorkflow", &["check workspace MEMBER"]),
    ("getWorkflow", &["check workflow CAN_VIEW"]),
    ("updateWorkflow", &["check workflow CAN_MANAGE"]),
    ("deleteWorkflow", &["check workflow IS_OWNER"]),
    ("getWorkflowPermissions", &["check workflow CAN_MANAGE"]),
    ("updateWorkflowPermissions", &["check workflow CAN_MANAGE"]),
    ("setWorkflowPaused", &["check workflow CAN_MANAGE"]),
    ("listWorkflowRuns", &["check workflow CAN_VIEW"]),
    ("runWorkflow", &["check workflow CAN_MANAGE_RUN"]),
    ("getWorkflowRun", &["check workflow CAN_VIEW"]),
    ("cancelWorkflowRun", &["check workflow CAN_MANAGE_RUN"]),
    ("repairWorkflowRun", &["check workflow CAN_MANAGE_RUN"]),
    ("listServingEndpoints", &["check workspace MEMBER"]),
    ("createServingEndpoint", &["check workspace MEMBER"]),
    ("getServingEndpoint", &["check serving_endpoint CAN_VIEW"]),
    (
        "updateServingEndpointConfig",
        &["check serving_endpoint CAN_MANAGE"],
    ),
    (
        "deleteServingEndpoint",
        &["check serving_endpoint CAN_MANAGE"],
    ),
    (
        "getServingEndpointUsage",
        &["check serving_endpoint CAN_VIEW"],
    ),
    ("listVectorSearchEndpoints", &["check workspace MEMBER"]),
    ("createVectorSearchEndpoint", &["check workspace MEMBER"]),
    (
        "deleteVectorSearchEndpoint",
        &["check vector_search_endpoint CAN_MANAGE"],
    ),
    ("listVectorIndexes", &["filter table SELECT"]),
    (
        "createVectorIndex",
        &["check vector_search_endpoint CAN_USE"],
    ),
    ("getVectorIndex", &["check table SELECT"]),
    ("deleteVectorIndex", &["check table MANAGE"]),
    ("syncVectorIndex", &["check table MANAGE"]),
    ("listFeatureTables", &["filter table SELECT"]),
    ("createFeatureTable", &["check schema CREATE TABLE"]),
    // Phase 17 (P17c): online feature serving.
    ("listOnlineTables", &["filter table SELECT"]),
    (
        "createOnlineTable",
        &["check table MANAGE", "check database_instance CAN_MANAGE"],
    ),
    ("listFeatureSpecs", &["filter function READ METADATA"]),
    (
        "createFeatureSpec",
        &[
            "check schema CREATE FUNCTION",
            "check table SELECT",
            "check function EXECUTE",
        ],
    ),
    ("getFeatureSpec", &["check function READ METADATA"]),
    (
        "searchObjects",
        &[
            "filter catalog BROWSE",
            "filter schema READ METADATA",
            "filter table READ METADATA",
            "filter volume READ METADATA",
            "filter function READ METADATA",
            "filter registered_model READ METADATA",
            "filter serving_endpoint CAN_VIEW",
            "filter table SELECT",
        ],
    ),
    ("getAiFunctionSettings", &["check workspace MEMBER"]),
    (
        "updateAiFunctionSettings",
        &["check workspace WORKSPACE_ADMIN"],
    ),
];

/// Phase 9: identities, workspace assignments, tokens, compute policies,
/// secret scopes and the permissions API (business-spec identity_objects,
/// entitlements, permissions_api). Checks the contract cannot express (a
/// rule set's manager role, the managing level of a permissions-API object,
/// run-as roles, CAN_USE on compute policies) are asked as the caller
/// through `explain`.
pub const IDENTITY_OPERATION_CHECKS: OperationChecks = &[
    ("listUsers", &["authenticated"]),
    ("createUser", &["check account ACCOUNT_ADMIN"]),
    ("getUser", &["authenticated"]),
    ("patchUser", &["check account ACCOUNT_ADMIN"]),
    ("deleteUser", &["check account ACCOUNT_ADMIN"]),
    ("listServicePrincipals", &["authenticated"]),
    ("createServicePrincipal", &["check account ACCOUNT_ADMIN"]),
    ("getServicePrincipal", &["authenticated"]),
    ("patchServicePrincipal", &["check account ACCOUNT_ADMIN"]),
    ("deleteServicePrincipal", &["check account ACCOUNT_ADMIN"]),
    (
        "listServicePrincipalSecrets",
        &["check service_principal SERVICE_PRINCIPAL_MANAGER"],
    ),
    (
        "createServicePrincipalSecret",
        &["check service_principal SERVICE_PRINCIPAL_MANAGER"],
    ),
    (
        "deleteServicePrincipalSecret",
        &["check service_principal SERVICE_PRINCIPAL_MANAGER"],
    ),
    ("issueOAuthToken", &["authenticated"]),
    ("exchangeToken", &["authenticated"]),
    ("listSignInAccounts", &["authenticated"]),
    ("getRuleSet", &["authenticated"]),
    ("updateRuleSet", &["authenticated"]),
    (
        "listWorkspaceAssignments",
        &["check workspace WORKSPACE_ADMIN"],
    ),
    (
        "setWorkspaceAssignment",
        &["check workspace WORKSPACE_ADMIN"],
    ),
    (
        "deleteWorkspaceAssignment",
        &["check workspace WORKSPACE_ADMIN"],
    ),
    ("getObjectPermissions", &["check workspace MEMBER"]),
    ("setObjectPermissions", &["check workspace MEMBER"]),
    ("updateObjectPermissions", &["check workspace MEMBER"]),
    ("getObjectPermissionLevels", &["check workspace MEMBER"]),
    ("listComputePolicies", &["check workspace MEMBER"]),
    ("createComputePolicy", &["check workspace WORKSPACE_ADMIN"]),
    ("updateComputePolicy", &["check workspace WORKSPACE_ADMIN"]),
    ("deleteComputePolicy", &["check workspace WORKSPACE_ADMIN"]),
    ("listSecretScopes", &["check workspace MEMBER"]),
    ("createSecretScope", &["check workspace MEMBER"]),
    ("deleteSecretScope", &["check secret_scope MANAGE"]),
    ("listSecrets", &["check secret_scope READ"]),
    ("listTokens", &["check tokens CAN_USE"]),
    ("createToken", &["check tokens CAN_USE"]),
    ("revokeToken", &["check tokens CAN_USE"]),
];

/// The platform plane's operations (ADR-024): their callers hold nothing
/// in any account, so no workspace gate runs and nothing is asked of an
/// authorization store. `check platform <staff role>` is answered from the
/// staff lists (LAKE_PLATFORM_ADMINS and, phase 11, the other roles'
/// lists; platform::staff); the deployments operations authenticate a byoc
/// deployment's token and need nothing more. Phase 11's own platform
/// operations are platform::STAFF_OPERATION_CHECKS.
pub const PLATFORM_OPERATION_CHECKS: OperationChecks = &[
    ("getPlatformPrincipal", &["authenticated"]),
    ("listAccounts", &["check platform VIEWER"]),
    ("createAccount", &["check platform PLATFORM_ADMIN"]),
    ("getAccount", &["check platform VIEWER"]),
    ("updateAccount", &["check platform PLATFORM_ADMIN"]),
    ("getDeploymentRecord", &["authenticated"]),
    ("reportDeploymentHealth", &["authenticated"]),
];

/// The can_* relation an x-authz entry evaluates: ACL levels on workspace
/// objects, otherwise the catalog's vocabulary (admin-scope levels and
/// privileges).
pub fn relation_of(object_type: Option<AuthzKind>, permission: &str) -> Option<String> {
    match object_type {
        Some(AuthzKind::Job | AuthzKind::Workflow) => {
            Some(AclLevel::parse(permission).ok()?.check_relation())
        }
        Some(AuthzKind::DatabaseInstance) => {
            Some(InstanceLevel::parse(permission).ok()?.check_relation())
        }
        Some(AuthzKind::Compute) => Some(ComputeLevel::parse(permission).ok()?.check_relation()),
        Some(AuthzKind::ServingEndpoint) => {
            Some(ServingLevel::parse(permission).ok()?.check_relation())
        }
        Some(AuthzKind::VectorSearchEndpoint) => {
            Some(VectorLevel::parse(permission).ok()?.check_relation())
        }
        Some(AuthzKind::Dashboard) => Some(
            crate::domain::dashboards::DashboardLevel::parse(permission)
                .ok()?
                .check_relation(),
        ),
        Some(AuthzKind::QaSpace) => Some(
            crate::domain::qa_spaces::QaSpaceLevel::parse(permission)
                .ok()?
                .check_relation(),
        ),
        // Never asked of a store: the staff lists answer it.
        Some(AuthzKind::Platform) => {
            let role = crate::domain::platform_ops::staff::StaffRole::parse(permission).ok()?;
            Some(role.check_relation())
        }
        Some(kind @ (AuthzKind::ComputePolicy | AuthzKind::SecretScope | AuthzKind::Tokens)) => {
            crate::domain::wsobjects::check_relation(kind, permission)
        }
        other => access::relation_of(other, permission),
    }
}

/// The declaration of operation `op` of this crate.
pub fn declaration(op: &'static str) -> AppResult<Declaration> {
    let account_ops = super::platform::ACCOUNT_OPERATION_CHECKS;
    let billing_ops = super::platform::billing::BILLING_ACCOUNT_OPERATION_CHECKS;
    let dashboard_ops = super::dashboards::DASHBOARD_OPERATION_CHECKS;
    let qa_ops = super::qa_spaces::QA_SPACE_OPERATION_CHECKS;
    let eval_ops = super::ai::evaluation::EVALUATION_OPERATION_CHECKS;
    let quality_ops = super::quality::QUALITY_OPERATION_CHECKS;
    let table = if IDENTITY_OPERATION_CHECKS.iter().any(|(o, _)| *o == op) {
        IDENTITY_OPERATION_CHECKS
    } else if dashboard_ops.iter().any(|(o, _)| *o == op) {
        dashboard_ops
    } else if qa_ops.iter().any(|(o, _)| *o == op) {
        qa_ops
    } else if eval_ops.iter().any(|(o, _)| *o == op) {
        eval_ops
    } else if quality_ops.iter().any(|(o, _)| *o == op) {
        quality_ops
    } else if account_ops.iter().any(|(o, _)| *o == op) {
        account_ops
    } else if billing_ops.iter().any(|(o, _)| *o == op) {
        billing_ops
    } else {
        OPERATION_CHECKS
    };
    Declaration::find(table, op, relation_of)
}

/// Every platform-plane operation: tenancy's and phase 11's.
pub fn platform_operations()
-> impl Iterator<Item = &'static (&'static str, &'static [&'static str])> {
    PLATFORM_OPERATION_CHECKS
        .iter()
        .chain(super::platform::STAFF_OPERATION_CHECKS)
        .chain(super::platform::billing::BILLING_STAFF_OPERATION_CHECKS)
}

/// Whether `op` is a platform-plane operation.
pub fn is_platform_operation(op: &str) -> bool {
    platform_operations().any(|(o, _)| *o == op)
}

/// Every operation the metastore serves with its x-authz: the catalog's,
/// then this crate's, then the platform plane's.
pub fn all_operations() -> impl Iterator<Item = &'static (&'static str, &'static [&'static str])> {
    access::OPERATION_CHECKS
        .iter()
        .chain(lake_catalog::application::metric_views::OPERATION_CHECKS)
        .chain(OPERATION_CHECKS)
        .chain(IDENTITY_OPERATION_CHECKS)
        .chain(super::dashboards::DASHBOARD_OPERATION_CHECKS)
        .chain(super::qa_spaces::QA_SPACE_OPERATION_CHECKS)
        .chain(super::quality::QUALITY_OPERATION_CHECKS)
        .chain(super::ai::evaluation::EVALUATION_OPERATION_CHECKS)
        .chain(super::platform::ACCOUNT_OPERATION_CHECKS)
        .chain(super::platform::billing::BILLING_ACCOUNT_OPERATION_CHECKS)
        .chain(platform_operations())
}

#[cfg(test)]
mod tests {
    use lake_kernel::application::authz::{CheckSpec, Mode};

    use super::*;

    #[test]
    fn every_declared_check_parses() {
        for (op, checks) in all_operations() {
            for c in *checks {
                if *c == "authenticated" {
                    continue;
                }
                assert!(CheckSpec::parse(c, relation_of).is_some(), "{op}: {c}");
            }
        }
    }

    #[test]
    fn parses_relations() {
        let parse = |s| CheckSpec::parse(s, relation_of);
        let s = parse("check schema EXTERNAL USE SCHEMA when external").unwrap();
        assert_eq!(s.relation, "can_external_use_schema");
        assert!(s.when_external);
        let s = parse("check job CAN_MANAGE_RUN").unwrap();
        assert_eq!(s.relation, "can_manage_run");
        let s = parse("filter any MANAGE").unwrap();
        assert_eq!((s.mode, s.object_type), (Mode::Filter, None));
        let s = parse("check workspace WORKSPACE_ADMIN").unwrap();
        assert_eq!(s.relation, "can_workspace_admin");
        assert!(parse("check workspace ACCOUNT_ADMIN").is_none());
    }

    #[test]
    fn no_operation_is_declared_twice() {
        let mut seen = std::collections::BTreeSet::new();
        for (op, _) in all_operations() {
            assert!(seen.insert(*op), "{op} is declared twice");
        }
    }
}
