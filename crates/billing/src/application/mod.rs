//! Billing use cases, one service per area, over the ports only. The
//! caller (crates/metastore's platform facade) has already enforced the
//! operation's staff role or ACCOUNT_ADMIN check; services here take the
//! acting name only to record who did what.
//!
//! `Billing::tick` is the periodic pass: rate new usage, close the last
//! cycle into drafts, finalize drafts past their review window, push
//! invoices the provider has not got yet, dun unpaid invoices and finished
//! trials, evaluate budgets, and refresh the accounts' list prices
//! (system.billing.list_prices). Every step is idempotent, so a pass that
//! fails half-way is simply run again.

pub mod budgets;
pub mod caps;
pub mod credits;
pub mod dunning;
pub mod invoicing;
pub mod list_prices;
pub mod payments;
pub mod prices;
pub mod rating;
pub mod views;

use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::profile::BillingProfile;
use crate::ports::{AccountDirectory, BillableAccount, BillingStore, PaymentProvider};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::DomainError;
use lake_kernel::ports::{Clock, IdGenerator};

/// Billing settings (no secrets).
#[derive(Clone, Debug)]
pub struct BillingSettings {
    /// Days a draft stays in review before it is finalized.
    pub review_days: i64,
    /// Days from finalization to the due date.
    pub payment_terms_days: i64,
    /// Hours after a cycle ends before it closes (late usage settles).
    pub close_lag_hours: i64,
    /// Length of a trial (platform_operations.pricing.plans.trial).
    pub trial_days: i64,
    /// Credit a trial account gets once (micros, whole cents).
    pub trial_credit_micros: i64,
    /// Currency of invoices whose book has no version in force.
    pub default_currency: String,
    /// The console base URL a payment-method page returns to.
    pub console_url: String,
}

impl Default for BillingSettings {
    fn default() -> Self {
        BillingSettings {
            review_days: 3,
            payment_terms_days: 14,
            close_lag_hours: 3,
            trial_days: 30,
            trial_credit_micros: 100_000_000,
            default_currency: "usd".into(),
            console_url: "http://localhost:3470".into(),
        }
    }
}

/// The billing ports the composition root builds.
#[derive(Clone)]
pub struct BillingPorts {
    pub store: Arc<dyn BillingStore>,
    pub provider: Arc<dyn PaymentProvider>,
    pub settings: BillingSettings,
}

/// Everything the services depend on.
pub struct BillingDeps {
    pub ports: BillingPorts,
    pub accounts: Arc<dyn AccountDirectory>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
}

/// Shared state of every billing service.
pub(crate) struct Ctx {
    store: Arc<dyn BillingStore>,
    provider: Arc<dyn PaymentProvider>,
    accounts: Arc<dyn AccountDirectory>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    settings: BillingSettings,
}

impl Ctx {
    fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    fn new_id(&self) -> Uuid {
        self.ids.new_id()
    }

    /// The account, NOT_FOUND when the registry has none.
    async fn account(&self, id: Uuid) -> AppResult<BillableAccount> {
        self.accounts
            .account(id)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Account, id))
    }

    /// The account's billing profile, empty when it has none yet.
    async fn profile(&self, account: Uuid) -> AppResult<BillingProfile> {
        Ok(self
            .store
            .profile(account)
            .await?
            .unwrap_or_else(|| BillingProfile::empty(account, self.now())))
    }
}

/// A state rule refused the call: FAILED_PRECONDITION.
pub(crate) fn precondition(e: DomainError) -> AppError {
    AppError::FailedPrecondition(format!("FAILED_PRECONDITION: {e}"))
}

/// A uuid request parameter (NOT_FOUND naming `what` when malformed).
pub fn parse_id(raw: &str, what: &'static str) -> AppResult<Uuid> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::not_found(Missing::Object(what), raw))
}

/// What one periodic pass did.
pub struct TickReport {
    pub rated: AppResult<u64>,
    pub drafted: AppResult<usize>,
    pub finalized: AppResult<usize>,
    pub pushed: AppResult<usize>,
    pub dunning: AppResult<dunning::DunningReport>,
    pub budget_alerts: AppResult<usize>,
    /// List-price rows written.
    pub list_prices: AppResult<u64>,
}

/// The billing services.
#[derive(Clone)]
pub struct Billing {
    pub prices: prices::PriceService,
    pub rating: rating::RatingService,
    pub invoices: invoicing::InvoiceService,
    pub credits: credits::CreditService,
    pub budgets: budgets::BudgetService,
    pub payments: payments::PaymentService,
    pub dunning: dunning::DunningService,
    pub views: views::ViewService,
    pub list_prices: list_prices::ListPriceService,
    /// Currency of a price version that names none.
    pub default_currency: String,
}

impl Billing {
    pub fn new(deps: BillingDeps) -> Self {
        let ctx = Arc::new(Ctx {
            store: deps.ports.store,
            provider: deps.ports.provider,
            accounts: deps.accounts,
            clock: deps.clock,
            ids: deps.ids,
            settings: deps.ports.settings,
        });
        Billing {
            default_currency: ctx.settings.default_currency.clone(),
            prices: prices::PriceService::new(ctx.clone()),
            rating: rating::RatingService::new(ctx.clone()),
            invoices: invoicing::InvoiceService::new(ctx.clone()),
            credits: credits::CreditService::new(ctx.clone()),
            budgets: budgets::BudgetService::new(ctx.clone()),
            payments: payments::PaymentService::new(ctx.clone()),
            dunning: dunning::DunningService::new(ctx.clone()),
            list_prices: list_prices::ListPriceService::new(ctx.clone()),
            views: views::ViewService::new(ctx),
        }
    }

    /// The provider's name (fake, stripe).
    pub fn provider(&self) -> &'static str {
        self.payments.provider()
    }

    /// One periodic pass, in order; each step runs even when an earlier
    /// one failed, and the caller logs the outcome.
    pub async fn tick(&self) -> TickReport {
        let rated = self.rating.run().await;
        let drafted = self.invoices.close().await;
        let finalized = self.invoices.finalize_due().await;
        let pushed = self.invoices.push_pending().await;
        let dunning = self.dunning.run().await;
        let budget_alerts = self.budgets.evaluate().await;
        let list_prices = self.list_prices.sync().await;
        TickReport {
            rated,
            drafted,
            finalized,
            pushed,
            dunning,
            budget_alerts,
            list_prices,
        }
    }
}
