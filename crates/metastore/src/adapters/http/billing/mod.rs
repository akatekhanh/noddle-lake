//! Routes of billing (ADR-034, business-spec platform_operations.pricing),
//! kept apart like phase 11's. Their operations are drafted in
//! .local/tasks/bill1-openapi-draft.yaml until the architect merges them
//! into contracts/openapi.yaml (the route guard compares the two).

mod account_handlers;
mod dto;
mod handlers;
mod views;

use axum::routing::on;

use super::{Route, route};
use account_handlers as a;
use handlers as h;

const BOOKS: &str = "/1.0/platform/billing/price-books";
const ACCOUNTS: &str = "/1.0/platform/billing/accounts";
const ACCOUNT: &str = "/1.0/platform/billing/accounts/{id}";
const CREDITS: &str = "/1.0/platform/billing/credits";
const INVOICES: &str = "/1.0/platform/billing/invoices";
const INVOICE: &str = "/1.0/platform/billing/invoices/{id}";
const MINE: &str = "/1.0/lake/account/billing";
const BUDGETS: &str = "/1.0/lake/account/billing/budgets";
const BUDGET: &str = "/1.0/lake/account/billing/budgets/{id}";

/// Billing operations with `x-audit-request-body: true`.
pub const AUDITED_BODIES_BILLING: &[&str] = &[
    "createPriceVersion",
    "setAccountPlan",
    "createCommitment",
    "setDunningHold",
    "grantCredit",
    "adjustInvoice",
    "issueCreditNote",
    "rerateUsage",
    "createBudget",
    "updateBudget",
    "selectAccountPlan",
];

/// operationId -> first openapi tag, for the billing operations.
pub const SERVICES_BILLING: &[(&str, &str)] = &[
    ("listPriceBooks", "platform"),
    ("createPriceVersion", "platform"),
    ("listBillingAccounts", "platform"),
    ("getBillingAccount", "platform"),
    ("setAccountPlan", "platform"),
    ("createCommitment", "platform"),
    ("setDunningHold", "platform"),
    ("listCredits", "platform"),
    ("grantCredit", "platform"),
    ("listInvoices", "platform"),
    ("getInvoice", "platform"),
    ("adjustInvoice", "platform"),
    ("finalizeInvoice", "platform"),
    ("issueCreditNote", "platform"),
    ("markInvoicePaid", "platform"),
    ("getDunningQueue", "platform"),
    ("runBillingCycle", "platform"),
    ("rerateUsage", "platform"),
    ("getRatedUsage", "platform"),
    ("receiveBillingWebhook", "platform"),
    ("getAccountBilling", "billing"),
    ("listAccountInvoices", "billing"),
    ("getAccountInvoice", "billing"),
    ("listAccountCredits", "billing"),
    ("listBudgets", "billing"),
    ("createBudget", "billing"),
    ("updateBudget", "billing"),
    ("deleteBudget", "billing"),
    ("createPaymentMethodSession", "billing"),
    ("getAccountRatedUsage", "billing"),
    ("selectAccountPlan", "billing"),
];

pub const ROUTES_BILLING: &[Route] = &[
    route("listPriceBooks", "get", BOOKS, |f| {
        on(f, h::list_price_books)
    }),
    route("createPriceVersion", "post", BOOKS, |f| {
        on(f, h::create_price_version)
    }),
    route("listBillingAccounts", "get", ACCOUNTS, |f| {
        on(f, h::list_accounts)
    }),
    route("getBillingAccount", "get", ACCOUNT, |f| {
        on(f, h::get_account)
    }),
    route(
        "setAccountPlan",
        "put",
        "/1.0/platform/billing/accounts/{id}/plan",
        |f| on(f, h::set_plan),
    ),
    route(
        "createCommitment",
        "post",
        "/1.0/platform/billing/accounts/{id}/commitments",
        |f| on(f, h::create_commitment),
    ),
    route(
        "setDunningHold",
        "post",
        "/1.0/platform/billing/accounts/{id}/dunning-hold",
        |f| on(f, h::set_dunning_hold),
    ),
    route("listCredits", "get", CREDITS, |f| on(f, h::list_credits)),
    route("grantCredit", "post", CREDITS, |f| on(f, h::grant_credit)),
    route("listInvoices", "get", INVOICES, |f| on(f, h::list_invoices)),
    route("getInvoice", "get", INVOICE, |f| on(f, h::get_invoice)),
    route(
        "adjustInvoice",
        "post",
        "/1.0/platform/billing/invoices/{id}/adjustments",
        |f| on(f, h::adjust_invoice),
    ),
    route(
        "finalizeInvoice",
        "post",
        "/1.0/platform/billing/invoices/{id}/finalize",
        |f| on(f, h::finalize_invoice),
    ),
    route(
        "issueCreditNote",
        "post",
        "/1.0/platform/billing/invoices/{id}/credit-notes",
        |f| on(f, h::issue_credit_note),
    ),
    route(
        "markInvoicePaid",
        "post",
        "/1.0/platform/billing/invoices/{id}/mark-paid",
        |f| on(f, h::mark_paid),
    ),
    route(
        "getDunningQueue",
        "get",
        "/1.0/platform/billing/dunning",
        |f| on(f, h::dunning_queue),
    ),
    route(
        "runBillingCycle",
        "post",
        "/1.0/platform/billing/run",
        |f| on(f, h::run_cycle),
    ),
    route("rerateUsage", "post", "/1.0/platform/billing/rerate", |f| {
        on(f, h::rerate)
    }),
    route(
        "getRatedUsage",
        "get",
        "/1.0/platform/billing/rated-usage",
        |f| on(f, h::rated_usage),
    ),
    route(
        "receiveBillingWebhook",
        "post",
        "/1.0/platform/billing/webhooks/{provider}",
        |f| on(f, h::webhook),
    ),
    route("getAccountBilling", "get", MINE, |f| on(f, a::overview)),
    route(
        "listAccountInvoices",
        "get",
        "/1.0/lake/account/billing/invoices",
        |f| on(f, a::list_invoices),
    ),
    route(
        "getAccountInvoice",
        "get",
        "/1.0/lake/account/billing/invoices/{id}",
        |f| on(f, a::get_invoice),
    ),
    route(
        "listAccountCredits",
        "get",
        "/1.0/lake/account/billing/credits",
        |f| on(f, a::list_credits),
    ),
    route("listBudgets", "get", BUDGETS, |f| on(f, a::list_budgets)),
    route("createBudget", "post", BUDGETS, |f| on(f, a::create_budget)),
    route("updateBudget", "put", BUDGET, |f| on(f, a::update_budget)),
    route("deleteBudget", "delete", BUDGET, |f| {
        on(f, a::delete_budget)
    }),
    route(
        "createPaymentMethodSession",
        "post",
        "/1.0/lake/account/billing/payment-method",
        |f| on(f, a::payment_method),
    ),
    route(
        "getAccountRatedUsage",
        "get",
        "/1.0/lake/account/billing/rated-usage",
        |f| on(f, a::rated_usage),
    ),
    route(
        "selectAccountPlan",
        "post",
        "/1.0/lake/account/billing/plan",
        |f| on(f, a::select_plan),
    ),
];
