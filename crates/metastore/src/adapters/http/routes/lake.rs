//! Lake API operations: jobs, workspaces, groups, serving, policies,
//! the account console and audit.

use axum::routing::on;

use super::super::{Route, route};
use super::super::{lake, scim};

const TABLE_POLICIES: &str = "/1.0/lake/tables/{full_name}/policies";
const ROW_FILTER: &str = "/1.0/lake/tables/{full_name}/row-filter";
const COLUMN_MASK: &str = "/1.0/lake/tables/{full_name}/column-masks/{column}";

pub const ROUTES: &[Route] = &[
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
    route(
        "getAiFunctionSettings",
        "get",
        "/1.0/lake/workspaces/{id}/ai-functions",
        |f| on(f, lake::ai_functions::get_ai_function_settings),
    ),
    route(
        "updateAiFunctionSettings",
        "put",
        "/1.0/lake/workspaces/{id}/ai-functions",
        |f| on(f, lake::ai_functions::update_ai_function_settings),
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
    route("getCurrentPrincipal", "get", "/1.0/lake/me", |f| {
        on(f, lake::account::me)
    }),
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
    route("listAuditEvents", "get", "/1.0/lake/audit-events", |f| {
        on(f, lake::audit::list_audit_events)
    }),
    route(
        "listWorkspaceAuditEvents",
        "get",
        "/1.0/lake/workspaces/{id}/audit-events",
        |f| on(f, lake::audit::list_workspace_audit_events),
    ),
    route("listSystemTables", "get", "/1.0/lake/system-tables", |f| {
        on(f, lake::audit::list_system_tables)
    }),
];
