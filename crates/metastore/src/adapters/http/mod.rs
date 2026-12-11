//! HTTP adapter (axum). Routes come from one table (ROUTES) whose entries
//! match contracts/openapi.yaml#paths; tests/contract_guards.rs compares them
//! (P-AUTHZ-02). Handlers are thin: parse, call one service, map the result.

pub mod auth;
pub mod error;
mod iceberg;
mod lake;
mod scim;
mod uc;

use std::sync::Arc;

use axum::Router;
use axum::routing::{MethodFilter, MethodRouter, on};

use crate::application::Services;
use crate::ports::TokenSigner;

#[derive(Clone)]
pub struct AppState {
    pub services: Arc<Services>,
    /// ADR-016 default: static development tokens (never deployable).
    pub dev_auth: bool,
    /// Verifies `job:<token>` bearer tokens.
    pub tokens: Arc<dyn TokenSigner>,
}

/// Builds the method router of one operation.
pub type Handler = fn(MethodFilter) -> MethodRouter<AppState>;

/// One registered operation: operationId, method, path relative to `/api`
/// (the openapi server URL), in openapi template syntax, and its handler.
#[derive(Clone, Copy)]
pub struct Route {
    pub operation: &'static str,
    pub method: &'static str,
    pub path: &'static str,
    pub handler: Handler,
}

const fn route(
    operation: &'static str,
    method: &'static str,
    path: &'static str,
    handler: Handler,
) -> Route {
    Route {
        operation,
        method,
        path,
        handler,
    }
}

const ICE_TABLE: &str =
    "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables/{table}";
const ICE_NAMESPACE: &str = "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}";
const TABLE_POLICIES: &str = "/1.0/lake/tables/{full_name}/policies";
const ROW_FILTER: &str = "/1.0/lake/tables/{full_name}/row-filter";
const COLUMN_MASK: &str = "/1.0/lake/tables/{full_name}/column-masks/{column}";

pub const ROUTES: &[Route] = &[
    route(
        "getMetastoreSummary",
        "get",
        "/2.1/unity-catalog/metastore_summary",
        |f| on(f, uc::metastore_summary),
    ),
    route("listCatalogs", "get", "/2.1/unity-catalog/catalogs", |f| {
        on(f, uc::list_catalogs)
    }),
    route(
        "createCatalog",
        "post",
        "/2.1/unity-catalog/catalogs",
        |f| on(f, uc::create_catalog),
    ),
    route(
        "getCatalog",
        "get",
        "/2.1/unity-catalog/catalogs/{name}",
        |f| on(f, uc::get_catalog),
    ),
    route(
        "updateCatalog",
        "patch",
        "/2.1/unity-catalog/catalogs/{name}",
        |f| on(f, uc::bindings::update_catalog),
    ),
    route(
        "getBindings",
        "get",
        "/2.1/unity-catalog/bindings/{securable_type}/{securable_name}",
        |f| on(f, uc::bindings::get_bindings),
    ),
    route(
        "updateBindings",
        "patch",
        "/2.1/unity-catalog/bindings/{securable_type}/{securable_name}",
        |f| on(f, uc::bindings::update_bindings),
    ),
    route("listSchemas", "get", "/2.1/unity-catalog/schemas", |f| {
        on(f, uc::list_schemas)
    }),
    route("createSchema", "post", "/2.1/unity-catalog/schemas", |f| {
        on(f, uc::create_schema)
    }),
    route("listTables", "get", "/2.1/unity-catalog/tables", |f| {
        on(f, uc::list_tables)
    }),
    route(
        "getTable",
        "get",
        "/2.1/unity-catalog/tables/{full_name}",
        |f| on(f, uc::get_table),
    ),
    route(
        "getPermissions",
        "get",
        "/2.1/unity-catalog/permissions/{securable_type}/{full_name}",
        |f| on(f, uc::grants::get_permissions),
    ),
    route(
        "updatePermissions",
        "patch",
        "/2.1/unity-catalog/permissions/{securable_type}/{full_name}",
        |f| on(f, uc::grants::update_permissions),
    ),
    route(
        "generateTemporaryTableCredentials",
        "post",
        "/2.1/unity-catalog/temporary-table-credentials",
        |f| on(f, uc::grants::temporary_table_credentials),
    ),
    route(
        "icebergGetConfig",
        "get",
        "/2.1/unity-catalog/iceberg/v1/config",
        |f| on(f, iceberg::config),
    ),
    route(
        "icebergListNamespaces",
        "get",
        "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces",
        |f| on(f, iceberg::list_namespaces),
    ),
    route(
        "icebergCreateNamespace",
        "post",
        "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces",
        |f| on(f, iceberg::create_namespace),
    ),
    route("icebergLoadNamespace", "get", ICE_NAMESPACE, |f| {
        on(f, iceberg::load_namespace)
    }),
    route("icebergNamespaceExists", "head", ICE_NAMESPACE, |f| {
        on(f, iceberg::namespace_exists)
    }),
    route(
        "icebergListTables",
        "get",
        "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables",
        |f| on(f, iceberg::list_tables),
    ),
    route(
        "icebergCreateTable",
        "post",
        "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables",
        |f| on(f, iceberg::tables::create_table),
    ),
    route("icebergLoadTable", "get", ICE_TABLE, |f| {
        on(f, iceberg::tables::load_table)
    }),
    route("icebergTableExists", "head", ICE_TABLE, |f| {
        on(f, iceberg::tables::table_exists)
    }),
    route("icebergCommitTable", "post", ICE_TABLE, |f| {
        on(f, iceberg::tables::commit_table)
    }),
    route("icebergDropTable", "delete", ICE_TABLE, |f| {
        on(f, iceberg::tables::drop_table)
    }),
    route(
        "icebergCommitTransaction",
        "post",
        "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/transactions/commit",
        |f| on(f, iceberg::tables::commit_transaction),
    ),
    route("listJobs", "get", "/1.0/lake/jobs", |f| {
        on(f, lake::list_jobs)
    }),
    route("submitJob", "post", "/1.0/lake/jobs", |f| {
        on(f, lake::submit_job)
    }),
    route("getJob", "get", "/1.0/lake/jobs/{id}", |f| {
        on(f, lake::get_job)
    }),
    route("cancelJob", "post", "/1.0/lake/jobs/{id}/cancel", |f| {
        on(f, lake::cancel_job)
    }),
    route(
        "getJobPermissions",
        "get",
        "/1.0/lake/jobs/{id}/permissions",
        |f| on(f, lake::get_job_permissions),
    ),
    route(
        "updateJobPermissions",
        "patch",
        "/1.0/lake/jobs/{id}/permissions",
        |f| on(f, lake::update_job_permissions),
    ),
    route("listWorkspaces", "get", "/1.0/lake/workspaces", |f| {
        on(f, lake::workspaces::list_workspaces)
    }),
    route("createWorkspace", "post", "/1.0/lake/workspaces", |f| {
        on(f, lake::workspaces::create_workspace)
    }),
    route("getWorkspace", "get", "/1.0/lake/workspaces/{id}", |f| {
        on(f, lake::workspaces::get_workspace)
    }),
    route(
        "listWorkspaceMembers",
        "get",
        "/1.0/lake/workspaces/{id}/members",
        |f| on(f, lake::workspaces::list_members),
    ),
    route(
        "updateWorkspaceMembers",
        "patch",
        "/1.0/lake/workspaces/{id}/members",
        |f| on(f, lake::workspaces::update_members),
    ),
    route("listGroups", "get", "/2.0/preview/scim/v2/Groups", |f| {
        on(f, scim::list_groups)
    }),
    route("createGroup", "post", "/2.0/preview/scim/v2/Groups", |f| {
        on(f, scim::create_group)
    }),
    route("getGroup", "get", "/2.0/preview/scim/v2/Groups/{id}", |f| {
        on(f, scim::get_group)
    }),
    route(
        "patchGroup",
        "patch",
        "/2.0/preview/scim/v2/Groups/{id}",
        |f| on(f, scim::patch_group),
    ),
    route(
        "deleteGroup",
        "delete",
        "/2.0/preview/scim/v2/Groups/{id}",
        |f| on(f, scim::delete_group),
    ),
    route("createDataToken", "post", "/1.0/lake/data-tokens", |f| {
        on(f, lake::serving::create_data_token)
    }),
    route("listMarts", "get", "/1.0/lake/serving/marts", |f| {
        on(f, lake::serving::list_marts)
    }),
    route("createMart", "post", "/1.0/lake/serving/marts", |f| {
        on(f, lake::serving::create_mart)
    }),
    route(
        "refreshMart",
        "post",
        "/1.0/lake/serving/marts/{id}/refresh",
        |f| on(f, lake::serving::refresh_mart),
    ),
    route("getTablePolicies", "get", TABLE_POLICIES, |f| {
        on(f, lake::policies::get_table_policies)
    }),
    route("setRowFilter", "put", ROW_FILTER, |f| {
        on(f, lake::policies::set_row_filter)
    }),
    route("removeRowFilter", "delete", ROW_FILTER, |f| {
        on(f, lake::policies::remove_row_filter)
    }),
    route("setColumnMask", "put", COLUMN_MASK, |f| {
        on(f, lake::policies::set_column_mask)
    }),
    route("removeColumnMask", "delete", COLUMN_MASK, |f| {
        on(f, lake::policies::remove_column_mask)
    }),
    route(
        "resolvePolicies",
        "post",
        "/1.0/lake/policies/resolve",
        |f| on(f, lake::policies::resolve_policies),
    ),
    route("listDatabaseInstances", "get", INSTANCES, |f| {
        on(f, lake::oltp::list_instances)
    }),
    route("createDatabaseInstance", "post", INSTANCES, |f| {
        on(f, lake::oltp::create_instance)
    }),
    route("getDatabaseInstance", "get", INSTANCE, |f| {
        on(f, lake::oltp::get_instance)
    }),
    route("deleteDatabaseInstance", "delete", INSTANCE, |f| {
        on(f, lake::oltp::delete_instance)
    }),
    route(
        "getDatabaseInstancePermissions",
        "get",
        INSTANCE_PERMISSIONS,
        |f| on(f, lake::oltp::get_instance_permissions),
    ),
    route(
        "updateDatabaseInstancePermissions",
        "patch",
        INSTANCE_PERMISSIONS,
        |f| on(f, lake::oltp::update_instance_permissions),
    ),
    route("listSyncedTables", "get", SYNCED_TABLES, |f| {
        on(f, lake::oltp::list_synced)
    }),
    route("createSyncedTable", "post", SYNCED_TABLES, |f| {
        on(f, lake::oltp::create_synced)
    }),
    route("getSyncedTable", "get", SYNCED_TABLE, |f| {
        on(f, lake::oltp::get_synced)
    }),
    route("deleteSyncedTable", "delete", SYNCED_TABLE, |f| {
        on(f, lake::oltp::delete_synced)
    }),
    route(
        "refreshSyncedTable",
        "post",
        "/1.0/lake/synced-tables/{id}/refresh",
        |f| on(f, lake::oltp::refresh_synced),
    ),
    route("listChangeFeeds", "get", CHANGE_FEEDS, |f| {
        on(f, lake::oltp::list_feeds)
    }),
    route("createChangeFeed", "post", CHANGE_FEEDS, |f| {
        on(f, lake::oltp::create_feed)
    }),
    route("getChangeFeed", "get", CHANGE_FEED, |f| {
        on(f, lake::oltp::get_feed)
    }),
    route("deleteChangeFeed", "delete", CHANGE_FEED, |f| {
        on(f, lake::oltp::delete_feed)
    }),
    route(
        "refreshChangeFeed",
        "post",
        "/1.0/lake/change-feeds/{id}/refresh",
        |f| on(f, lake::oltp::refresh_feed),
    ),
    route("getCurrentPrincipal", "get", "/1.0/lake/me", |f| {
        on(f, lake::account::me)
    }),
    route(
        "getEffectivePermissions",
        "get",
        "/2.1/unity-catalog/effective-permissions/{securable_type}/{full_name}",
        |f| on(f, uc::effective::get_effective_permissions),
    ),
    route(
        "getSchema",
        "get",
        "/2.1/unity-catalog/schemas/{full_name}",
        |f| on(f, uc::get_schema),
    ),
    route(
        "listAccountWorkspaces",
        "get",
        "/1.0/lake/account/workspaces",
        |f| on(f, lake::account::list_account_workspaces),
    ),
    route(
        "listAccountWorkspaceMembers",
        "get",
        "/1.0/lake/account/workspaces/{id}/members",
        |f| on(f, lake::account::list_account_workspace_members),
    ),
    route(
        "getDataPlanes",
        "get",
        "/1.0/lake/account/data-planes",
        |f| on(f, lake::account::data_planes),
    ),
];

const INSTANCES: &str = "/1.0/lake/database-instances";
const INSTANCE: &str = "/1.0/lake/database-instances/{name}";
const INSTANCE_PERMISSIONS: &str = "/1.0/lake/database-instances/{name}/permissions";
const SYNCED_TABLES: &str = "/1.0/lake/synced-tables";
const SYNCED_TABLE: &str = "/1.0/lake/synced-tables/{id}";
const CHANGE_FEEDS: &str = "/1.0/lake/change-feeds";
const CHANGE_FEED: &str = "/1.0/lake/change-feeds/{id}";

fn filter(method: &str) -> Option<MethodFilter> {
    match method {
        "get" => Some(MethodFilter::GET),
        "post" => Some(MethodFilter::POST),
        "put" => Some(MethodFilter::PUT),
        "patch" => Some(MethodFilter::PATCH),
        "delete" => Some(MethodFilter::DELETE),
        "head" => Some(MethodFilter::HEAD),
        _ => None,
    }
}

/// The full router: every route under `/api`, nothing else registered.
pub fn router(state: AppState) -> anyhow::Result<Router> {
    let mut router = Router::new();
    for r in ROUTES {
        let method = filter(r.method).ok_or_else(|| {
            anyhow::anyhow!("route {}: unsupported method {}", r.operation, r.method)
        })?;
        router = router.route(&format!("/api{}", r.path), (r.handler)(method));
    }
    Ok(router.with_state(state))
}
