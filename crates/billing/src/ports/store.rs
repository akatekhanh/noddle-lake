//! The billing store, one trait per area; `BillingStore` is all of them,
//! so one adapter (Postgres, or the in-memory one) serves every area.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::alerts::Alert;
use crate::domain::budgets::{Budget, BudgetScope};
use crate::domain::credits::{Commitment, Credit};
use crate::domain::invoices::{CreditNote, Draft, Invoice, InvoiceLine, InvoiceStatus};
use crate::domain::list_prices::ListPrice;
use crate::domain::plans::PlanAssignment;
use crate::domain::price_book::PriceVersion;
use crate::domain::profile::BillingProfile;
use crate::domain::rating::{RatedLine, UsageLine};
use lake_kernel::application::AppResult;

#[async_trait]
pub trait PriceBookStore: Send + Sync {
    /// Every version of every book (a few hundred rows at most).
    async fn price_versions(&self) -> AppResult<Vec<PriceVersion>>;
    /// ALREADY_EXISTS when the book and mode have that version.
    async fn insert_price_version(&self, version: &PriceVersion) -> AppResult<()>;
    /// Plan history of one account, or of all.
    async fn plan_history(&self, account: Option<Uuid>) -> AppResult<Vec<PlanAssignment>>;
    async fn insert_plan(&self, plan: &PlanAssignment) -> AppResult<()>;
}

/// The usage ledger (platform.usage_records), read-only.
#[async_trait]
pub trait UsageFeed: Send + Sync {
    /// Records with seq above `after`, in seq order.
    async fn usage_after(&self, after: i64, limit: usize) -> AppResult<Vec<UsageLine>>;
    /// Records of `[from, to)` (by usage hour), optionally of one account,
    /// with seq above `after`, in seq order.
    async fn usage_between(
        &self,
        account: Option<Uuid>,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
        after: i64,
        limit: usize,
    ) -> AppResult<Vec<UsageLine>>;
}

/// How a rated-usage summary is grouped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RatedGroup {
    Day,
    Account,
    Workspace,
    Meter,
    Product,
    Plan,
}

impl RatedGroup {
    pub const ALL: [RatedGroup; 6] = [
        RatedGroup::Day,
        RatedGroup::Account,
        RatedGroup::Workspace,
        RatedGroup::Meter,
        RatedGroup::Product,
        RatedGroup::Plan,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RatedGroup::Day => "day",
            RatedGroup::Account => "account",
            RatedGroup::Workspace => "workspace",
            RatedGroup::Meter => "meter",
            RatedGroup::Product => "product",
            RatedGroup::Plan => "plan",
        }
    }
}

/// Which rated lines a summary covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RatedFilter {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub account_id: Option<Uuid>,
    pub workspace_id: Option<Uuid>,
    pub meter: Option<String>,
}

/// One row of a rated-usage summary; ungrouped columns are None.
#[derive(Clone, Debug, PartialEq)]
pub struct RatedRow {
    pub day: Option<DateTime<Utc>>,
    pub account_id: Option<Uuid>,
    pub workspace_id: Option<Uuid>,
    pub meter: Option<String>,
    pub unit: Option<String>,
    pub product: Option<String>,
    pub plan: Option<String>,
    /// Meaningful only when grouped by meter.
    pub quantity: f64,
    pub amount_micros: i64,
    pub lines: i64,
}

#[async_trait]
pub trait RatedLedger: Send + Sync {
    /// The ledger seq the rating job has rated up to.
    async fn rating_cursor(&self) -> AppResult<i64>;
    /// Insert lines (an id already rated is left alone) and move the
    /// cursor to `cursor`, in one transaction. Returns how many were new.
    async fn save_rated(&self, lines: &[RatedLine], cursor: i64) -> AppResult<u64>;
    /// Insert or replace lines not billed on an invoice yet (re-rating);
    /// returns how many were written.
    async fn rerate(&self, lines: &[RatedLine]) -> AppResult<u64>;
    /// The account's lines with no invoice whose hour is before `before`.
    async fn unbilled(&self, account: Uuid, before: DateTime<Utc>) -> AppResult<Vec<RatedLine>>;
    async fn rated_summary(
        &self,
        filter: &RatedFilter,
        groups: &[RatedGroup],
    ) -> AppResult<Vec<RatedRow>>;
    /// Rated amount of the account in a scope over `[from, to)`.
    async fn spent(
        &self,
        account: Uuid,
        scope: &BudgetScope,
        period: (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<i64>;
}

/// Which invoices a listing covers, newest period first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InvoiceFilter {
    pub account_id: Option<Uuid>,
    pub status: Option<InvoiceStatus>,
    pub limit: usize,
}

#[async_trait]
pub trait InvoiceStore: Send + Sync {
    /// Insert the draft with its lines, mark its rated lines billed, draw
    /// its credits and settle its commitments, in one transaction. False
    /// when the account already has an invoice for the period.
    async fn create_draft(&self, draft: &Draft) -> AppResult<bool>;
    /// One invoice with its lines.
    async fn invoice(&self, id: Uuid) -> AppResult<Option<Invoice>>;
    async fn invoice_by_provider_id(&self, provider_invoice_id: &str)
    -> AppResult<Option<Invoice>>;
    /// Invoices without their lines.
    async fn invoices(&self, filter: &InvoiceFilter) -> AppResult<Vec<Invoice>>;
    async fn has_invoice(&self, account: Uuid, period_start: DateTime<Utc>) -> AppResult<bool>;
    /// Save status, totals, dates and provider fields (lines are not
    /// rewritten; `new_line` is appended when given).
    async fn save_invoice(
        &self,
        invoice: &Invoice,
        new_line: Option<&InvoiceLine>,
    ) -> AppResult<()>;
    /// Insert the note and save its invoice (and the account credit it
    /// became, if any) in one transaction.
    async fn insert_credit_note(
        &self,
        note: &CreditNote,
        invoice: &Invoice,
        account_credit: Option<&Credit>,
    ) -> AppResult<()>;
    async fn save_credit_note(&self, note: &CreditNote) -> AppResult<()>;
    async fn credit_notes(&self, invoice: Uuid) -> AppResult<Vec<CreditNote>>;
    /// Subtotal of the account's invoices for periods inside `[from, to)`.
    async fn billed_between(
        &self,
        account: Uuid,
        period: (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<i64>;
}

#[async_trait]
pub trait CreditStore: Send + Sync {
    /// Credits of one account or all, newest grant first.
    async fn credits(&self, account: Option<Uuid>) -> AppResult<Vec<Credit>>;
    async fn insert_credit(&self, credit: &Credit) -> AppResult<()>;
    async fn commitments(&self, account: Option<Uuid>) -> AppResult<Vec<Commitment>>;
    /// Insert a commitment and, for a prepaid one, its credit.
    async fn insert_commitment(
        &self,
        commitment: &Commitment,
        credit: Option<&Credit>,
    ) -> AppResult<()>;
}

#[async_trait]
pub trait BudgetStore: Send + Sync {
    async fn budgets(&self, account: Option<Uuid>) -> AppResult<Vec<Budget>>;
    async fn budget(&self, id: Uuid) -> AppResult<Option<Budget>>;
    /// Insert or replace.
    async fn save_budget(&self, budget: &Budget) -> AppResult<()>;
    /// False when the account has no such budget.
    async fn delete_budget(&self, account: Uuid, id: Uuid) -> AppResult<bool>;
}

#[async_trait]
pub trait BillingProfileStore: Send + Sync {
    async fn profile(&self, account: Uuid) -> AppResult<Option<BillingProfile>>;
    async fn profiles(&self) -> AppResult<Vec<BillingProfile>>;
    /// Insert or replace.
    async fn save_profile(&self, profile: &BillingProfile) -> AppResult<()>;
    async fn profile_by_customer(
        &self,
        provider: &str,
        customer_ref: &str,
    ) -> AppResult<Option<BillingProfile>>;
    /// False when an alert with its dedupe key exists.
    async fn insert_alert(&self, alert: &Alert) -> AppResult<bool>;
    /// Newest first.
    async fn alerts(&self, account: Option<Uuid>, limit: usize) -> AppResult<Vec<Alert>>;
    /// Record a webhook event; false when it was seen before (replays are ignored).
    async fn record_webhook(
        &self,
        provider: &str,
        event_id: &str,
        kind: &str,
        at: DateTime<Utc>,
    ) -> AppResult<bool>;
}

/// The source of system.billing.list_prices: each account's list prices,
/// each row with the export cursor of its last change.
#[async_trait]
pub trait ListPriceStore: Send + Sync {
    /// Insert new rows and rewrite changed ones (a changed row takes a new
    /// cursor, so the export carries it again); unchanged rows are left
    /// alone and no row is ever deleted. Returns how many were written.
    async fn save_list_prices(&self, rows: &[ListPrice]) -> AppResult<u64>;
}

/// Every area of the billing store.
pub trait BillingStore:
    PriceBookStore
    + UsageFeed
    + RatedLedger
    + InvoiceStore
    + CreditStore
    + BudgetStore
    + BillingProfileStore
    + ListPriceStore
{
}

impl<T> BillingStore for T where
    T: PriceBookStore
        + UsageFeed
        + RatedLedger
        + InvoiceStore
        + CreditStore
        + BudgetStore
        + BillingProfileStore
        + ListPriceStore
{
}
