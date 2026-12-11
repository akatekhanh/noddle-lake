//! HTTP adapter (axum). Routes come from one table (ROUTES) whose entries
//! match contracts/openapi.yaml#paths; tests/contract_guards.rs compares them
//! (P-AUTHZ-02). Handlers are thin: parse, call one service, map the result.

pub mod auth;
pub mod error;
mod iceberg;
mod lake;
mod uc;

use std::sync::Arc;

use axum::Router;
use axum::routing::{MethodFilter, MethodRouter, on};

use crate::application::Services;

#[derive(Clone)]
pub struct AppState {
    pub services: Arc<Services>,
    /// ADR-016 default: static development tokens (never deployable).
    pub dev_auth: bool,
}

/// One registered operation: operationId, method, path relative to `/api`
/// (the openapi server URL), in openapi template syntax.
#[derive(Clone, Copy, Debug)]
pub struct Route {
    pub operation: &'static str,
    pub method: &'static str,
    pub path: &'static str,
}

pub const ROUTES: &[Route] = &[
    Route {
        operation: "getMetastoreSummary",
        method: "get",
        path: "/2.1/unity-catalog/metastore_summary",
    },
    Route {
        operation: "listCatalogs",
        method: "get",
        path: "/2.1/unity-catalog/catalogs",
    },
    Route {
        operation: "createCatalog",
        method: "post",
        path: "/2.1/unity-catalog/catalogs",
    },
    Route {
        operation: "getCatalog",
        method: "get",
        path: "/2.1/unity-catalog/catalogs/{name}",
    },
    Route {
        operation: "listSchemas",
        method: "get",
        path: "/2.1/unity-catalog/schemas",
    },
    Route {
        operation: "createSchema",
        method: "post",
        path: "/2.1/unity-catalog/schemas",
    },
    Route {
        operation: "listTables",
        method: "get",
        path: "/2.1/unity-catalog/tables",
    },
    Route {
        operation: "getTable",
        method: "get",
        path: "/2.1/unity-catalog/tables/{full_name}",
    },
    Route {
        operation: "getPermissions",
        method: "get",
        path: "/2.1/unity-catalog/permissions/{securable_type}/{full_name}",
    },
    Route {
        operation: "updatePermissions",
        method: "patch",
        path: "/2.1/unity-catalog/permissions/{securable_type}/{full_name}",
    },
    Route {
        operation: "generateTemporaryTableCredentials",
        method: "post",
        path: "/2.1/unity-catalog/temporary-table-credentials",
    },
    Route {
        operation: "icebergGetConfig",
        method: "get",
        path: "/2.1/unity-catalog/iceberg/v1/config",
    },
    Route {
        operation: "icebergListNamespaces",
        method: "get",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces",
    },
    Route {
        operation: "icebergCreateNamespace",
        method: "post",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces",
    },
    Route {
        operation: "icebergLoadNamespace",
        method: "get",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}",
    },
    Route {
        operation: "icebergNamespaceExists",
        method: "head",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}",
    },
    Route {
        operation: "icebergListTables",
        method: "get",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables",
    },
    Route {
        operation: "icebergCreateTable",
        method: "post",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables",
    },
    Route {
        operation: "icebergLoadTable",
        method: "get",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables/{table}",
    },
    Route {
        operation: "icebergTableExists",
        method: "head",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables/{table}",
    },
    Route {
        operation: "icebergCommitTable",
        method: "post",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables/{table}",
    },
    Route {
        operation: "icebergDropTable",
        method: "delete",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables/{table}",
    },
    Route {
        operation: "icebergCommitTransaction",
        method: "post",
        path: "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/transactions/commit",
    },
    Route {
        operation: "submitJob",
        method: "post",
        path: "/1.0/lake/jobs",
    },
    Route {
        operation: "getJob",
        method: "get",
        path: "/1.0/lake/jobs/{id}",
    },
    Route {
        operation: "cancelJob",
        method: "post",
        path: "/1.0/lake/jobs/{id}/cancel",
    },
    Route {
        operation: "getJobPermissions",
        method: "get",
        path: "/1.0/lake/jobs/{id}/permissions",
    },
    Route {
        operation: "updateJobPermissions",
        method: "patch",
        path: "/1.0/lake/jobs/{id}/permissions",
    },
];

fn filter(method: &str) -> MethodFilter {
    match method {
        "get" => MethodFilter::GET,
        "post" => MethodFilter::POST,
        "patch" => MethodFilter::PATCH,
        "delete" => MethodFilter::DELETE,
        "head" => MethodFilter::HEAD,
        other => panic!("unsupported method {other}"),
    }
}

fn handler(r: &Route) -> MethodRouter<AppState> {
    let f = filter(r.method);
    match r.operation {
        "getMetastoreSummary" => on(f, uc::metastore_summary),
        "listCatalogs" => on(f, uc::list_catalogs),
        "createCatalog" => on(f, uc::create_catalog),
        "getCatalog" => on(f, uc::get_catalog),
        "listSchemas" => on(f, uc::list_schemas),
        "createSchema" => on(f, uc::create_schema),
        "listTables" => on(f, uc::list_tables),
        "getTable" => on(f, uc::get_table),
        "getPermissions" => on(f, uc::grants::get_permissions),
        "updatePermissions" => on(f, uc::grants::update_permissions),
        "generateTemporaryTableCredentials" => on(f, uc::grants::temporary_table_credentials),
        "icebergGetConfig" => on(f, iceberg::config),
        "icebergListNamespaces" => on(f, iceberg::list_namespaces),
        "icebergCreateNamespace" => on(f, iceberg::create_namespace),
        "icebergLoadNamespace" => on(f, iceberg::load_namespace),
        "icebergNamespaceExists" => on(f, iceberg::namespace_exists),
        "icebergListTables" => on(f, iceberg::list_tables),
        "icebergCreateTable" => on(f, iceberg::tables::create_table),
        "icebergLoadTable" => on(f, iceberg::tables::load_table),
        "icebergTableExists" => on(f, iceberg::tables::table_exists),
        "icebergCommitTable" => on(f, iceberg::tables::commit_table),
        "icebergDropTable" => on(f, iceberg::tables::drop_table),
        "icebergCommitTransaction" => on(f, iceberg::tables::commit_transaction),
        "submitJob" => on(f, lake::submit_job),
        "getJob" => on(f, lake::get_job),
        "cancelJob" => on(f, lake::cancel_job),
        "getJobPermissions" => on(f, lake::get_job_permissions),
        "updateJobPermissions" => on(f, lake::update_job_permissions),
        other => panic!("route {other} has no handler"),
    }
}

/// The full router: every route under `/api`, nothing else registered.
pub fn router(state: AppState) -> Router {
    let mut router = Router::new();
    for r in ROUTES {
        router = router.route(&format!("/api{}", r.path), handler(r));
    }
    router.with_state(state)
}
