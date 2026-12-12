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
/// UNAUTHENTICATED for a deactivated user.
pub(super) async fn admit(
    state: &AppState,
    parts: &Parts,
    principal: &Principal,
    account: &Account,
) -> AppResult<()> {
    let Some(operation) = operation_at(parts.extensions.get::<MatchedPath>(), &parts.method) else {
        return Ok(());
    };
    if let Some(product) = product_of(operation) {
        require_product(account, product)?;
    }
    require_writable(account, parts.method.as_str(), operation)?;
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
