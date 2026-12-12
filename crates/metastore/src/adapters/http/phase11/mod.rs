//! Routes of phase 11 (business-spec platform_operations), kept apart from
//! the area tables like phase 9's. Their operations are drafted in
//! .local/tasks/pl1-openapi-draft.yaml until the architect merges them into
//! contracts/openapi.yaml (the route guard compares the two).

mod dto;
mod fleet_dto;
mod handlers;

use axum::routing::on;

use super::{Route, route};
use handlers as h;

const USAGE: &str = "/1.0/platform/usage";
const SUPPORT: &str = "/1.0/platform/support-access";
const NOTICES: &str = "/1.0/platform/notices";
const RELEASES: &str = "/1.0/platform/releases";
const ACCOUNT_SUPPORT: &str = "/1.0/lake/account/support-access";
const ACCOUNT_CLOSURE: &str = "/1.0/lake/account/closure";

/// Phase 11 operations with `x-audit-request-body: true`.
pub const AUDITED_BODIES11: &[&str] = &[
    "requestSupportAccess",
    "publishNotice",
    "createRelease",
    "promoteRelease",
    "updateAccountFleetSettings",
    "setFeatureFlag",
    "requestAccountClosure",
];

/// operationId -> first openapi tag, for the phase 11 operations.
pub const SERVICES11: &[(&str, &str)] = &[
    ("getPlatformUsage", "platform"),
    ("runUsageRollup", "platform"),
    ("listStaff", "platform"),
    ("listPlatformAuditEvents", "platform"),
    ("listSupportAccess", "platform"),
    ("requestSupportAccess", "platform"),
    ("withdrawSupportAccess", "platform"),
    ("getSupportAccountView", "platform"),
    ("listAccountClosures", "platform"),
    ("confirmAccountClosure", "platform"),
    ("cancelAccountClosure", "platform"),
    ("listNotices", "platform"),
    ("publishNotice", "platform"),
    ("withdrawNotice", "platform"),
    ("getFleet", "platform"),
    ("createRelease", "platform"),
    ("promoteRelease", "platform"),
    ("updateAccountFleetSettings", "platform"),
    ("setFeatureFlag", "platform"),
    ("getAccountUsage", "billing"),
    ("listAccountSupportAccess", "billing"),
    ("approveSupportAccess", "billing"),
    ("denySupportAccess", "billing"),
    ("revokeSupportAccess", "billing"),
    ("getAccountClosure", "billing"),
    ("requestAccountClosure", "billing"),
    ("withdrawAccountClosure", "billing"),
    ("listActiveNotices", "billing"),
];

pub const ROUTES11: &[Route] = &[
    route("getPlatformUsage", "get", USAGE, |f| {
        on(f, h::platform_usage)
    }),
    route(
        "runUsageRollup",
        "post",
        "/1.0/platform/usage/rollup",
        |f| on(f, h::run_rollup),
    ),
    route("listStaff", "get", "/1.0/platform/staff", |f| {
        on(f, h::list_staff)
    }),
    route(
        "listPlatformAuditEvents",
        "get",
        "/1.0/platform/audit",
        |f| on(f, h::platform_audit),
    ),
    route("listSupportAccess", "get", SUPPORT, |f| {
        on(f, h::list_support)
    }),
    route("requestSupportAccess", "post", SUPPORT, |f| {
        on(f, h::request_support)
    }),
    route(
        "withdrawSupportAccess",
        "post",
        "/1.0/platform/support-access/{id}/withdraw",
        |f| on(f, h::withdraw_support),
    ),
    route(
        "getSupportAccountView",
        "get",
        "/1.0/platform/support-access/{id}/view",
        |f| on(f, h::support_view),
    ),
    route(
        "listAccountClosures",
        "get",
        "/1.0/platform/closures",
        |f| on(f, h::list_closures),
    ),
    route(
        "confirmAccountClosure",
        "post",
        "/1.0/platform/accounts/{id}/closure/confirm",
        |f| on(f, h::confirm_closure),
    ),
    route(
        "cancelAccountClosure",
        "post",
        "/1.0/platform/accounts/{id}/closure/cancel",
        |f| on(f, h::cancel_closure),
    ),
    route("listNotices", "get", NOTICES, |f| on(f, h::list_notices)),
    route("publishNotice", "post", NOTICES, |f| {
        on(f, h::publish_notice)
    }),
    route(
        "withdrawNotice",
        "delete",
        "/1.0/platform/notices/{id}",
        |f| on(f, h::withdraw_notice),
    ),
    route("getFleet", "get", "/1.0/platform/fleet", |f| {
        on(f, h::get_fleet)
    }),
    route("createRelease", "post", RELEASES, |f| {
        on(f, h::create_release)
    }),
    route(
        "promoteRelease",
        "post",
        "/1.0/platform/releases/{id}/promote",
        |f| on(f, h::promote_release),
    ),
    route(
        "updateAccountFleetSettings",
        "patch",
        "/1.0/platform/accounts/{id}/fleet-settings",
        |f| on(f, h::update_fleet_settings),
    ),
    route(
        "setFeatureFlag",
        "put",
        "/1.0/platform/accounts/{id}/feature-flags/{flag}",
        |f| on(f, h::set_feature_flag),
    ),
    route("getAccountUsage", "get", "/1.0/lake/account/usage", |f| {
        on(f, h::account_usage)
    }),
    route("listAccountSupportAccess", "get", ACCOUNT_SUPPORT, |f| {
        on(f, h::account_support)
    }),
    route(
        "approveSupportAccess",
        "post",
        "/1.0/lake/account/support-access/{id}/approve",
        |f| on(f, h::approve_support),
    ),
    route(
        "denySupportAccess",
        "post",
        "/1.0/lake/account/support-access/{id}/deny",
        |f| on(f, h::deny_support),
    ),
    route(
        "revokeSupportAccess",
        "post",
        "/1.0/lake/account/support-access/{id}/revoke",
        |f| on(f, h::revoke_support),
    ),
    route("getAccountClosure", "get", ACCOUNT_CLOSURE, |f| {
        on(f, h::get_closure)
    }),
    route("requestAccountClosure", "post", ACCOUNT_CLOSURE, |f| {
        on(f, h::request_closure)
    }),
    route(
        "withdrawAccountClosure",
        "post",
        "/1.0/lake/account/closure/withdraw",
        |f| on(f, h::withdraw_closure),
    ),
    route("listActiveNotices", "get", "/1.0/lake/notices", |f| {
        on(f, h::active_notices)
    }),
];
