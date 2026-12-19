//! Platform plane (tenancy, ADR-024), data-plane registrations and the AI
//! platform (phase 10).

use axum::routing::on;

use super::super::{Route, route};
use super::super::{lake, platform};

const SERVING_ENDPOINTS: &str = "/1.0/lake/serving-endpoints";
const SERVING_ENDPOINT: &str = "/1.0/lake/serving-endpoints/{name}";
const SERVING_ENDPOINT_USAGE: &str = "/1.0/lake/serving-endpoints/{name}/usage";
const VECTOR_ENDPOINTS: &str = "/1.0/lake/vector-search/endpoints";
const VECTOR_ENDPOINT: &str = "/1.0/lake/vector-search/endpoints/{name}";
const VECTOR_INDEXES: &str = "/1.0/lake/vector-search/indexes";
const VECTOR_INDEX: &str = "/1.0/lake/vector-search/indexes/{name}";
const VECTOR_INDEX_SYNC: &str = "/1.0/lake/vector-search/indexes/{name}/sync";
const FEATURE_TABLES: &str = "/1.0/lake/feature-tables";
const ONLINE_TABLES: &str = "/1.0/lake/online-tables";
const FEATURE_SPECS: &str = "/1.0/lake/feature-specs";
const FEATURE_SPEC: &str = "/1.0/lake/feature-specs/{name}";
const ACCOUNTS: &str = "/1.0/platform/accounts";
const ACCOUNT: &str = "/1.0/platform/accounts/{id}";
const DEPLOYMENT_RECORD: &str = "/1.0/platform/deployments/{id}/record";
const DEPLOYMENT_REPORTS: &str = "/1.0/platform/deployments/{id}/reports";
const REGISTRATIONS: &str = "/1.0/lake/account/data-planes/registrations";
const REGISTRATION_AGENTS: &str = "/1.0/lake/account/data-planes/registrations/{id}/agents";

pub const ROUTES: &[Route] = &[
    route("getPlatformPrincipal", "get", "/1.0/platform/me", |f| {
        on(f, platform::get_platform_principal)
    }),
    route("listAccounts", "get", ACCOUNTS, |f| {
        on(f, platform::list_accounts)
    }),
    route("createAccount", "post", ACCOUNTS, |f| {
        on(f, platform::create_account)
    }),
    route("getAccount", "get", ACCOUNT, |f| {
        on(f, platform::get_account)
    }),
    route("updateAccount", "patch", ACCOUNT, |f| {
        on(f, platform::update_account)
    }),
    route("getDeploymentRecord", "get", DEPLOYMENT_RECORD, |f| {
        on(f, platform::get_deployment_record)
    }),
    route("reportDeploymentHealth", "post", DEPLOYMENT_REPORTS, |f| {
        on(f, platform::report_deployment_health)
    }),
    route("getAccountSummary", "get", "/1.0/lake/account", |f| {
        on(f, platform::get_account_summary)
    }),
    route("listDataPlaneRegistrations", "get", REGISTRATIONS, |f| {
        on(f, platform::list_data_plane_registrations)
    }),
    route("registerDataPlane", "post", REGISTRATIONS, |f| {
        on(f, platform::register_data_plane)
    }),
    route("updateDataPlaneAgents", "post", REGISTRATION_AGENTS, |f| {
        on(f, platform::update_data_plane_agents)
    }),
    route("listServingEndpoints", "get", SERVING_ENDPOINTS, |f| {
        on(f, lake::ai::list_endpoints)
    }),
    route("createServingEndpoint", "post", SERVING_ENDPOINTS, |f| {
        on(f, lake::ai::create_endpoint)
    }),
    route("getServingEndpoint", "get", SERVING_ENDPOINT, |f| {
        on(f, lake::ai::get_endpoint)
    }),
    route(
        "updateServingEndpointConfig",
        "put",
        SERVING_ENDPOINT,
        |f| on(f, lake::ai::update_endpoint),
    ),
    route("deleteServingEndpoint", "delete", SERVING_ENDPOINT, |f| {
        on(f, lake::ai::delete_endpoint)
    }),
    route(
        "getServingEndpointUsage",
        "get",
        SERVING_ENDPOINT_USAGE,
        |f| on(f, lake::ai::endpoint_usage),
    ),
    route("listVectorSearchEndpoints", "get", VECTOR_ENDPOINTS, |f| {
        on(f, lake::ai::list_vector_endpoints)
    }),
    route(
        "createVectorSearchEndpoint",
        "post",
        VECTOR_ENDPOINTS,
        |f| on(f, lake::ai::create_vector_endpoint),
    ),
    route(
        "deleteVectorSearchEndpoint",
        "delete",
        VECTOR_ENDPOINT,
        |f| on(f, lake::ai::delete_vector_endpoint),
    ),
    route("listVectorIndexes", "get", VECTOR_INDEXES, |f| {
        on(f, lake::ai::list_indexes)
    }),
    route("createVectorIndex", "post", VECTOR_INDEXES, |f| {
        on(f, lake::ai::create_index)
    }),
    route("getVectorIndex", "get", VECTOR_INDEX, |f| {
        on(f, lake::ai::get_index)
    }),
    route("deleteVectorIndex", "delete", VECTOR_INDEX, |f| {
        on(f, lake::ai::delete_index)
    }),
    route("syncVectorIndex", "post", VECTOR_INDEX_SYNC, |f| {
        on(f, lake::ai::sync_index)
    }),
    route("listFeatureTables", "get", FEATURE_TABLES, |f| {
        on(f, lake::ai::list_feature_tables)
    }),
    route("createFeatureTable", "post", FEATURE_TABLES, |f| {
        on(f, lake::ai::create_feature_table)
    }),
    // Phase 17 (P17c): online feature serving.
    route("listOnlineTables", "get", ONLINE_TABLES, |f| {
        on(f, lake::feature_serving::list_online_tables)
    }),
    route("createOnlineTable", "post", ONLINE_TABLES, |f| {
        on(f, lake::feature_serving::create_online_table)
    }),
    route("listFeatureSpecs", "get", FEATURE_SPECS, |f| {
        on(f, lake::feature_serving::list_feature_specs)
    }),
    route("createFeatureSpec", "post", FEATURE_SPECS, |f| {
        on(f, lake::feature_serving::create_feature_spec)
    }),
    route("getFeatureSpec", "get", FEATURE_SPEC, |f| {
        on(f, lake::feature_serving::get_feature_spec)
    }),
];
