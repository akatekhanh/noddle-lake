//! Compute, database instances (OLTP), query history and workflows.

use axum::routing::on;

use super::super::lake;
use super::super::{Route, route};

const WORKFLOWS: &str = "/1.0/lake/workflows";
const WORKFLOW: &str = "/1.0/lake/workflows/{id}";
const WORKFLOW_PERMISSIONS: &str = "/1.0/lake/workflows/{id}/permissions";
const WORKFLOW_RUNS: &str = "/1.0/lake/workflows/{id}/runs";
const WORKFLOW_RUN: &str = "/1.0/lake/workflows/{id}/runs/{run_id}";
const WORKFLOW_RUN_CANCEL: &str = "/1.0/lake/workflows/{id}/runs/{run_id}/cancel";
const WORKFLOW_RUN_REPAIR: &str = "/1.0/lake/workflows/{id}/runs/{run_id}/repair";
const COMPUTES: &str = "/1.0/lake/computes";
const COMPUTE: &str = "/1.0/lake/computes/{id}";
const COMPUTE_PERMISSIONS: &str = "/1.0/lake/computes/{id}/permissions";
const INSTANCES: &str = "/1.0/lake/database-instances";
const INSTANCE: &str = "/1.0/lake/database-instances/{name}";
const INSTANCE_PERMISSIONS: &str = "/1.0/lake/database-instances/{name}/permissions";
const SYNCED_TABLES: &str = "/1.0/lake/synced-tables";
const SYNCED_TABLE: &str = "/1.0/lake/synced-tables/{id}";
const CHANGE_FEEDS: &str = "/1.0/lake/change-feeds";
const CHANGE_FEED: &str = "/1.0/lake/change-feeds/{id}";

pub const ROUTES: &[Route] = &[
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
    route("listEngines", "get", "/1.0/lake/engines", |f| {
        on(f, lake::compute::list_engines)
    }),
    route("listComputes", "get", COMPUTES, |f| {
        on(f, lake::compute::list_computes)
    }),
    route("createCompute", "post", COMPUTES, |f| {
        on(f, lake::compute::create_compute)
    }),
    route("getCompute", "get", COMPUTE, |f| {
        on(f, lake::compute::get_compute)
    }),
    route("updateCompute", "patch", COMPUTE, |f| {
        on(f, lake::compute::update_compute)
    }),
    route("deleteCompute", "delete", COMPUTE, |f| {
        on(f, lake::compute::delete_compute)
    }),
    route("getComputePermissions", "get", COMPUTE_PERMISSIONS, |f| {
        on(f, lake::compute::get_compute_permissions)
    }),
    route(
        "updateComputePermissions",
        "patch",
        COMPUTE_PERMISSIONS,
        |f| on(f, lake::compute::update_compute_permissions),
    ),
    route(
        "startCompute",
        "post",
        "/1.0/lake/computes/{id}/start",
        |f| on(f, lake::compute::start_compute),
    ),
    route("stopCompute", "post", "/1.0/lake/computes/{id}/stop", |f| {
        on(f, lake::compute::stop_compute)
    }),
    route(
        "getComputeConnection",
        "get",
        "/1.0/lake/computes/{id}/connection",
        |f| on(f, lake::compute::get_compute_connection),
    ),
    route(
        "rotateComputeSecret",
        "post",
        "/1.0/lake/computes/{id}/secret",
        |f| on(f, lake::compute::rotate_compute_secret),
    ),
    route(
        "getComputeHealth",
        "get",
        "/1.0/lake/computes/{id}/health",
        |f| on(f, lake::compute::get_compute_health),
    ),
    route("listQueryHistory", "get", "/1.0/lake/query-history", |f| {
        on(f, lake::daily::list_query_history)
    }),
    route(
        "setDatabaseInstanceState",
        "post",
        "/1.0/lake/database-instances/{name}/state",
        |f| on(f, lake::daily::set_instance_state),
    ),
    route(
        "listDatabaseBackups",
        "get",
        "/1.0/lake/database-instances/{name}/backups",
        |f| on(f, lake::daily::list_backups),
    ),
    route(
        "createDatabaseBackup",
        "post",
        "/1.0/lake/database-instances/{name}/backups",
        |f| on(f, lake::daily::create_backup),
    ),
    route("listWorkflows", "get", WORKFLOWS, |f| {
        on(f, lake::workflows::list_workflows)
    }),
    route("createWorkflow", "post", WORKFLOWS, |f| {
        on(f, lake::workflows::create_workflow)
    }),
    route("getWorkflow", "get", WORKFLOW, |f| {
        on(f, lake::workflows::get_workflow)
    }),
    route("updateWorkflow", "put", WORKFLOW, |f| {
        on(f, lake::workflows::update_workflow)
    }),
    route("deleteWorkflow", "delete", WORKFLOW, |f| {
        on(f, lake::workflows::delete_workflow)
    }),
    route("getWorkflowPermissions", "get", WORKFLOW_PERMISSIONS, |f| {
        on(f, lake::workflows::get_workflow_permissions)
    }),
    route(
        "updateWorkflowPermissions",
        "patch",
        WORKFLOW_PERMISSIONS,
        |f| on(f, lake::workflows::update_workflow_permissions),
    ),
    route(
        "setWorkflowPaused",
        "post",
        "/1.0/lake/workflows/{id}/pause",
        |f| on(f, lake::workflows::set_workflow_paused),
    ),
    route("listWorkflowRuns", "get", WORKFLOW_RUNS, |f| {
        on(f, lake::workflows::list_workflow_runs)
    }),
    route("runWorkflow", "post", WORKFLOW_RUNS, |f| {
        on(f, lake::workflows::run_workflow)
    }),
    route("getWorkflowRun", "get", WORKFLOW_RUN, |f| {
        on(f, lake::workflows::get_workflow_run)
    }),
    route("cancelWorkflowRun", "post", WORKFLOW_RUN_CANCEL, |f| {
        on(f, lake::workflows::cancel_workflow_run)
    }),
    route("repairWorkflowRun", "post", WORKFLOW_RUN_REPAIR, |f| {
        on(f, lake::workflows::repair_workflow_run)
    }),
];
