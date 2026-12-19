//! Unity Catalog and Iceberg REST operations (served at /2.1/unity-catalog).

use axum::routing::on;

use super::super::{Route, route};
use super::super::{iceberg, uc};

const ICE_TABLE: &str =
    "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables/{table}";
const ICE_NAMESPACE: &str = "/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}";
const METASTORES: &str = "/2.1/unity-catalog/metastores";
const METASTORE: &str = "/2.1/unity-catalog/metastores/{id}";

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
        "deleteCatalog",
        "delete",
        "/2.1/unity-catalog/catalogs/{name}",
        |f| on(f, uc::delete_catalog),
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
        "updateTable",
        "patch",
        "/2.1/unity-catalog/tables/{full_name}",
        |f| on(f, uc::tables::update_table),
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
    route("listMetastores", "get", METASTORES, |f| {
        on(f, uc::metastores::list_metastores)
    }),
    route("getMetastore", "get", METASTORE, |f| {
        on(f, uc::metastores::get_metastore)
    }),
    route("updateMetastore", "patch", METASTORE, |f| {
        on(f, uc::metastores::update_metastore)
    }),
];
