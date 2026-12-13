//! The account console's billing operations: ACCOUNT_ADMIN of the calling
//! account, which only ever sees and changes its own billing.

use std::sync::Arc;

use uuid::Uuid;

use super::super::super::Core;
use lake_billing::application::Billing;
use lake_billing::application::budgets::BudgetStatus;
use lake_billing::application::parse_id;
use lake_billing::application::views::{AccountBilling, RatedQuery};
use lake_billing::domain::budgets::BudgetDraft;
use lake_billing::domain::credits::Credit;
use lake_billing::domain::invoices::{CreditNote, Invoice};
use lake_billing::domain::plans::PlanAssignment;
use lake_billing::ports::{PaymentMethodSession, RatedFilter, RatedGroup, RatedRow};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal};

#[derive(Clone)]
pub struct AccountBillingOps {
    pub(super) core: Arc<Core>,
    engine: Arc<Billing>,
}

impl AccountBillingOps {
    pub(super) fn new(core: Arc<Core>, engine: Arc<Billing>) -> Self {
        AccountBillingOps { core, engine }
    }

    /// The calling account, after the operation's ACCOUNT_ADMIN check.
    async fn admin(&self, op: &'static str, p: &Principal) -> AppResult<Uuid> {
        let account = p.tenant.account_id;
        let g = self.core.guard(op, p).await?;
        g.check("check account ACCOUNT_ADMIN", AuthzKind::Account, account)
            .await?;
        Ok(account)
    }

    /// getAccountBilling: plan, month to date, balance, alerts.
    pub async fn overview(&self, p: &Principal) -> AppResult<AccountBilling> {
        let account = self.admin("getAccountBilling", p).await?;
        self.engine.views.account(account).await
    }

    /// listAccountInvoices: finalized and draft invoices of the account.
    pub async fn invoices(&self, p: &Principal) -> AppResult<Vec<Invoice>> {
        let account = self.admin("listAccountInvoices", p).await?;
        self.engine.invoices.list(Some(account), None).await
    }

    /// getAccountInvoice: NOT_FOUND for another account's invoice.
    pub async fn invoice(&self, p: &Principal, id: &str) -> AppResult<(Invoice, Vec<CreditNote>)> {
        let account = self.admin("getAccountInvoice", p).await?;
        let id = parse_id(id, "invoice id")?;
        let missing = || AppError::not_found(Missing::Object("invoice"), id);
        let found = match self.engine.invoices.get(id).await {
            Err(AppError::NotFound(..)) => return Err(missing()),
            other => other?,
        };
        if found.0.account_id != account {
            return Err(missing());
        }
        Ok(found)
    }

    /// listAccountCredits.
    pub async fn credits(&self, p: &Principal) -> AppResult<Vec<Credit>> {
        let account = self.admin("listAccountCredits", p).await?;
        self.engine.credits.list(Some(account)).await
    }

    /// listBudgets: with what each scope spent this cycle.
    pub async fn budgets(&self, p: &Principal) -> AppResult<Vec<BudgetStatus>> {
        let account = self.admin("listBudgets", p).await?;
        self.engine.budgets.list(account).await
    }

    /// createBudget.
    pub async fn create_budget(
        &self,
        p: &Principal,
        draft: &BudgetDraft,
    ) -> AppResult<BudgetStatus> {
        let account = self.admin("createBudget", p).await?;
        self.engine.budgets.create(account, draft, &p.name).await
    }

    /// updateBudget: a new revision (its thresholds alert again).
    pub async fn update_budget(
        &self,
        p: &Principal,
        id: &str,
        draft: &BudgetDraft,
    ) -> AppResult<BudgetStatus> {
        let account = self.admin("updateBudget", p).await?;
        let id = parse_id(id, "budget id")?;
        self.engine.budgets.update(account, id, draft).await
    }

    /// deleteBudget.
    pub async fn delete_budget(&self, p: &Principal, id: &str) -> AppResult<()> {
        let account = self.admin("deleteBudget", p).await?;
        let id = parse_id(id, "budget id")?;
        self.engine.budgets.delete(account, id).await
    }

    /// createPaymentMethodSession: the provider's hosted page.
    pub async fn payment_method(&self, p: &Principal) -> AppResult<PaymentMethodSession> {
        let account = self.admin("createPaymentMethodSession", p).await?;
        self.engine.payments.payment_method_session(account).await
    }

    /// getAccountRatedUsage: the account's own rated usage, never another's.
    pub async fn rated(
        &self,
        p: &Principal,
        q: &RatedQuery,
    ) -> AppResult<(RatedFilter, Vec<RatedRow>)> {
        let account = self.admin("getAccountRatedUsage", p).await?;
        let q = RatedQuery {
            account_id: Some(account),
            groups: q
                .groups
                .iter()
                .copied()
                .filter(|g| *g != RatedGroup::Account)
                .collect(),
            ..q.clone()
        };
        self.engine.views.rated(&q).await
    }

    /// selectAccountPlan: an account admin moves to pay as you go (a payment
    /// method on file first); other plans are set by BILLING_ADMIN.
    pub async fn select_plan(&self, p: &Principal, plan: &str) -> AppResult<PlanAssignment> {
        let account = self.admin("selectAccountPlan", p).await?;
        self.engine.prices.select_plan(account, plan, &p.name).await
    }
}
