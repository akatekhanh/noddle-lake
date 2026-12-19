//! The admission gate every Caller passes after authentication: the
//! account's products (openapi `x-product`, business-spec product_rules)
//! and the caller's workspace entitlements (business-spec entitlements;
//! IdentityService::admit). tests/contract_guards.rs checks
//! OPERATION_PRODUCTS against `x-product` in contracts/openapi.yaml.

use axum::extract::MatchedPath;
use axum::http::request::Parts;

use super::AppState;
use super::audit::{operation_at, service_of};
use crate::application::authz::all_operations;
use crate::application::identity::Admission;
use crate::application::platform::support_reads;
use crate::application::tenancy::{require_product, require_writable};
use crate::domain::{Account, Product};
use lake_kernel::application::AppResult;
use lake_kernel::domain::Principal;

const L: Product = Product::Lakehouse;
const AI: Product = Product::Ai;

/// operationId -> the product (`x-product`) it belongs to; operations not
/// listed belong to every account.
pub const OPERATION_PRODUCTS: &[(&str, Product)] = &[
    ("listJobs", L),
    ("getQualityMonitor", L),
    ("createQualityMonitor", L),
    ("updateQualityMonitor", L),
    ("deleteQualityMonitor", L),
    ("listQualityMonitorRefreshes", L),
    ("runQualityMonitorRefresh", L),
    ("submitJob", L),
    ("getJob", L),
    ("cancelJob", L),
    ("getJobPermissions", L),
    ("updateJobPermissions", L),
    ("listMarts", L),
    ("createMart", L),
    ("refreshMart", L),
    ("runServingQuery", L),
    ("listDatabaseInstances", L),
    ("createDatabaseInstance", L),
    ("getDatabaseInstance", L),
    ("deleteDatabaseInstance", L),
    ("getDatabaseInstancePermissions", L),
    ("updateDatabaseInstancePermissions", L),
    ("listSyncedTables", L),
    ("createSyncedTable", L),
    ("getSyncedTable", L),
    ("deleteSyncedTable", L),
    ("refreshSyncedTable", L),
    ("listChangeFeeds", L),
    ("createChangeFeed", L),
    ("getChangeFeed", L),
    ("deleteChangeFeed", L),
    ("refreshChangeFeed", L),
    ("listWorkflows", L),
    ("createWorkflow", L),
    ("getWorkflow", L),
    ("updateWorkflow", L),
    ("deleteWorkflow", L),
    ("getWorkflowPermissions", L),
    ("updateWorkflowPermissions", L),
    ("setWorkflowPaused", L),
    ("listWorkflowRuns", L),
    ("runWorkflow", L),
    ("getWorkflowRun", L),
    ("cancelWorkflowRun", L),
    ("repairWorkflowRun", L),
    ("listDashboards", L),
    ("createDashboard", L),
    ("getDashboard", L),
    ("updateDashboard", L),
    ("deleteDashboard", L),
    ("publishDashboard", L),
    ("executeStatement", L),
    ("getStatement", L),
    ("cancelStatement", L),
    ("getStatementProfile", L),
    ("listQueryHistory", L),
    ("setDatabaseInstanceState", L),
    ("generateDatabaseCredential", L),
    ("listDatabaseBackups", L),
    ("createDatabaseBackup", L),
    ("listServingEndpoints", AI),
    ("createServingEndpoint", AI),
    ("getServingEndpoint", AI),
    ("updateServingEndpointConfig", AI),
    ("deleteServingEndpoint", AI),
    ("getServingEndpointUsage", AI),
    ("queryServingEndpoint", AI),
    ("createChatCompletion", AI),
    ("createEmbeddings", AI),
    ("exportServingEndpointTraces", AI),
    ("listServingEndpointTraces", AI),
    ("getServingEndpointTrace", AI),
    ("listVectorSearchEndpoints", AI),
    ("createVectorSearchEndpoint", AI),
    ("deleteVectorSearchEndpoint", AI),
    ("listVectorIndexes", AI),
    ("createVectorIndex", AI),
    ("getVectorIndex", AI),
    ("deleteVectorIndex", AI),
    ("syncVectorIndex", AI),
    ("queryVectorIndex", AI),
    ("listFeatureTables", AI),
    ("createFeatureTable", AI),
    ("listOnlineTables", AI),
    ("createOnlineTable", AI),
    ("listFeatureSpecs", AI),
    ("createFeatureSpec", AI),
    ("getFeatureSpec", AI),
    ("getAiFunctionSettings", AI),
    ("updateAiFunctionSettings", AI),
    // Phase 15: the SQL assistant (AI gateway).
    ("askSqlAssistant", AI),
    // Phase 16: Q&A spaces (metastore) and their conversations (AI gateway).
    ("listQaSpaces", AI),
    ("createQaSpace", AI),
    ("getQaSpace", AI),
    ("updateQaSpace", AI),
    ("deleteQaSpace", AI),
    ("createQaConversation", AI),
    ("listQaConversations", AI),
    ("getQaConversation", AI),
    ("askQaSpace", AI),
    ("rateQaMessage", AI),
    ("listQaFeedback", AI),
    ("runQaBenchmarks", AI),
    // Phase 16: the managed MCP servers (AI gateway).
    ("mcpFunctions", AI),
    ("mcpVectorSearch", AI),
    ("mcpSql", AI),
    ("mcpQaSpace", AI),
    // Phase 17 (P17a): agents, evaluation and the review app.
    ("createAgentVersion", AI),
    ("listEvaluationDatasets", AI),
    ("createEvaluationDataset", AI),
    ("deleteEvaluationDataset", AI),
    ("listEvaluationRuns", AI),
    ("createEvaluationRun", AI),
    ("getEvaluationRun", AI),
    ("scoreEvaluationExample", AI),
    ("appendEvaluationRows", AI),
    ("createTraceAssessment", AI),
    ("listTraceAssessments", AI),
];

/// The product `operation` belongs to, if any.
pub fn product_of(operation: &str) -> Option<Product> {
    OPERATION_PRODUCTS
        .iter()
        .find(|(op, _)| *op == operation)
        .map(|(_, p)| *p)
}

/// PERMISSION_DENIED when the account lacks the operation's product or the
/// caller lacks the entitlement its area needs in the calling workspace;
/// UNAUTHENTICATED for a deactivated user. A support-access principal
/// (`support:<staff>`) has no entitlements: its grant admits it into the
/// read-only operations of support_reads and nothing else.
pub(super) async fn admit(
    state: &AppState,
    parts: &Parts,
    principal: &Principal,
    account: &Account,
) -> AppResult<()> {
    let operation = operation_at(parts.extensions.get::<MatchedPath>(), &parts.method);
    if principal.support_staff().is_some() {
        support_reads::may_call(operation, parts.method.as_str())?;
    }
    let Some(operation) = operation else {
        return Ok(());
    };
    if let Some(product) = product_of(operation) {
        require_product(account, product)?;
    }
    require_writable(account, parts.method.as_str(), operation)?;
    if principal.support_staff().is_some() {
        return Ok(());
    }
    let checks = all_operations()
        .find(|(op, _)| *op == operation)
        .map(|(_, c)| *c)
        .unwrap_or_default();
    let call = Admission {
        operation,
        tag: service_of(operation).unwrap_or_default(),
        checks,
    };
    state.services.identity.admit(principal, call).await
}

#[cfg(test)]
mod tests {
    use super::super::all_routes;
    use crate::application::platform::support_reads::SUPPORT_READ_OPERATIONS;

    // covers("AC-PLAT-02")
    #[test]
    fn support_reads_are_get_routes() {
        for op in SUPPORT_READ_OPERATIONS {
            let routes: Vec<_> = all_routes().filter(|r| r.operation == *op).collect();
            assert!(!routes.is_empty(), "{op} is not a route");
            assert!(
                routes.iter().all(|r| r.method == "get"),
                "{op} is not a GET"
            );
            assert!(
                routes.iter().all(|r| !r.path.starts_with("/1.0/platform")),
                "{op} is a platform operation"
            );
        }
    }
}
