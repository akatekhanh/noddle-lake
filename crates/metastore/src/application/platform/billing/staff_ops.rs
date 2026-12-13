//! The platform API's billing operations: each checks its staff role
//! (BILLING_ADMIN or VIEWER) and every change is a platform audit entry
//! (and one in the account's log when it acts on an account).

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::staff::{Change, guard, record};
use super::BillingOps;
use crate::domain::platform_ops::staff::StaffRole;
use lake_billing::application::dunning::DunningEntry;
use lake_billing::application::parse_id;
use lake_billing::application::payments::WebhookOutcome;
use lake_billing::application::views::{AccountBilling, AccountLine, RatedQuery};
use lake_billing::domain::credits::{Commitment, Credit, CreditGrant};
use lake_billing::domain::invoices::{CreditNote, Invoice, InvoiceStatus};
use lake_billing::domain::plans::PlanAssignment;
use lake_billing::domain::price_book::{NewPriceVersion, PriceVersion};
use lake_billing::domain::profile::BillingProfile;
use lake_billing::ports::{RatedFilter, RatedRow};
use lake_kernel::application::{AppError, AppResult, Missing};

/// createCommitment's request.
pub struct CommitmentRequest<'a> {
    pub kind: &'a str,
    pub amount_micros: i64,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

/// What runBillingCycle did; a failed step is reported, the rest still run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CycleSummary {
    pub rated: u64,
    pub drafted: usize,
    pub finalized: usize,
    pub pushed: usize,
    pub reminders: usize,
    pub suspended: usize,
    pub trials_ended: usize,
    pub budget_alerts: usize,
    pub errors: Vec<String>,
}

fn take<T: Default>(step: &str, r: AppResult<T>, errors: &mut Vec<String>) -> T {
    r.unwrap_or_else(|e| {
        errors.push(format!("{step}: {e}"));
        T::default()
    })
}

fn optional_id(raw: Option<&str>, what: &'static str) -> AppResult<Option<Uuid>> {
    raw.filter(|s| !s.is_empty())
        .map(|s| parse_id(s, what))
        .transpose()
}

fn status(raw: Option<&str>) -> AppResult<Option<InvoiceStatus>> {
    raw.filter(|s| !s.is_empty())
        .map(|s| InvoiceStatus::parse(s).map_err(AppError::from))
        .transpose()
}

impl BillingOps {
    fn staff(&self, op: &'static str, caller: &str) -> AppResult<Vec<StaffRole>> {
        guard(&self.core, op, caller)
    }

    async fn audit(
        &self,
        (caller, roles): (&str, &[StaffRole]),
        op: &str,
        (account, target): (Option<Uuid>, Option<String>),
        after: Value,
    ) -> AppResult<()> {
        let change = Change {
            account,
            target,
            before: None,
            after: Some(after),
        };
        record(&self.core, (caller, roles), op, change).await
    }

    /// listPriceBooks: every version of every book.
    pub async fn price_books(&self, caller: &str) -> AppResult<Vec<PriceVersion>> {
        self.staff("listPriceBooks", caller)?;
        self.engine.prices.versions().await
    }

    /// createPriceVersion: a new version, in force from a future hour.
    pub async fn create_price_version(
        &self,
        caller: &str,
        request: &NewPriceVersion,
    ) -> AppResult<PriceVersion> {
        let roles = self.staff("createPriceVersion", caller)?;
        let v = self.engine.prices.create_version(request, caller).await?;
        let after = json!({"book": v.book, "mode": v.mode.as_str(), "version": v.version,
            "effective_from": v.effective_from, "entries": v.entries.len()});
        let target = Some(format!("price_book:{}", v.book));
        self.audit(
            (caller, &roles),
            "createPriceVersion",
            (None, target),
            after,
        )
        .await?;
        Ok(v)
    }

    /// listBillingAccounts: every account's plan, month to date and balance.
    pub async fn accounts(&self, caller: &str) -> AppResult<Vec<AccountLine>> {
        self.staff("listBillingAccounts", caller)?;
        self.engine.views.accounts().await
    }

    /// getBillingAccount.
    pub async fn account(&self, caller: &str, id: &str) -> AppResult<AccountBilling> {
        self.staff("getBillingAccount", caller)?;
        self.engine.views.account(parse_id(id, "account id")?).await
    }

    /// setAccountPlan: from the next hour.
    pub async fn set_plan(
        &self,
        caller: &str,
        id: &str,
        (plan, book): (&str, Option<&str>),
    ) -> AppResult<PlanAssignment> {
        let roles = self.staff("setAccountPlan", caller)?;
        let account = parse_id(id, "account id")?;
        let a = self
            .engine
            .prices
            .set_plan(account, plan, book, caller)
            .await?;
        let after =
            json!({"plan": a.plan.as_str(), "book": a.book, "effective_from": a.effective_from});
        self.audit(
            (caller, &roles),
            "setAccountPlan",
            (Some(account), None),
            after,
        )
        .await?;
        Ok(a)
    }

    /// createCommitment.
    pub async fn commit(
        &self,
        caller: &str,
        id: &str,
        r: &CommitmentRequest<'_>,
    ) -> AppResult<Commitment> {
        let roles = self.staff("createCommitment", caller)?;
        let account = parse_id(id, "account id")?;
        let term = (r.starts_at, r.ends_at);
        let c = self
            .engine
            .credits
            .commit(account, (r.kind, r.amount_micros), term, caller)
            .await?;
        let after = json!({"id": c.id, "kind": c.kind.as_str(), "amount_micros": c.amount_micros,
            "starts_at": c.starts_at, "ends_at": c.ends_at});
        self.audit(
            (caller, &roles),
            "createCommitment",
            (Some(account), None),
            after,
        )
        .await?;
        Ok(c)
    }

    /// setDunningHold: no reminders or suspension until `until`; an
    /// account billing suspended is reinstated.
    pub async fn hold(
        &self,
        caller: &str,
        id: &str,
        (until, reason): (DateTime<Utc>, &str),
    ) -> AppResult<BillingProfile> {
        let roles = self.staff("setDunningHold", caller)?;
        let account = parse_id(id, "account id")?;
        let p = self.engine.dunning.hold(account, until, reason).await?;
        let after = json!({"until": until, "reason": reason});
        self.audit(
            (caller, &roles),
            "setDunningHold",
            (Some(account), None),
            after,
        )
        .await?;
        Ok(p)
    }

    /// listCredits: of one account or all.
    pub async fn credits(&self, caller: &str, account: Option<&str>) -> AppResult<Vec<Credit>> {
        self.staff("listCredits", caller)?;
        let account = optional_id(account, "account_id")?;
        self.engine.credits.list(account).await
    }

    /// grantCredit: a trial or promotion credit.
    pub async fn grant_credit(
        &self,
        caller: &str,
        id: &str,
        grant: &CreditGrant<'_>,
    ) -> AppResult<Credit> {
        let roles = self.staff("grantCredit", caller)?;
        let account = parse_id(id, "account_id")?;
        let c = self.engine.credits.grant(account, grant, caller).await?;
        let after = json!({"id": c.id, "kind": c.kind.as_str(), "amount_micros": c.amount_micros,
            "expires_at": c.expires_at, "reason": c.reason});
        self.audit(
            (caller, &roles),
            "grantCredit",
            (Some(account), None),
            after,
        )
        .await?;
        Ok(c)
    }

    /// listInvoices: optionally of one account and one status.
    pub async fn invoices(
        &self,
        caller: &str,
        (account, state): (Option<&str>, Option<&str>),
    ) -> AppResult<Vec<Invoice>> {
        self.staff("listInvoices", caller)?;
        let account = optional_id(account, "account_id")?;
        self.engine.invoices.list(account, status(state)?).await
    }

    /// getInvoice: with its lines and credit notes.
    pub async fn invoice(&self, caller: &str, id: &str) -> AppResult<(Invoice, Vec<CreditNote>)> {
        self.staff("getInvoice", caller)?;
        self.engine.invoices.get(parse_id(id, "invoice id")?).await
    }

    async fn audit_invoice(
        &self,
        (caller, roles): (&str, &[StaffRole]),
        op: &str,
        invoice: &Invoice,
        extra: Value,
    ) -> AppResult<()> {
        let after = json!({"status": invoice.status.as_str(), "total_micros": invoice.total_micros,
            "detail": extra});
        let target = Some(format!("invoice:{}", invoice.number));
        self.audit(
            (caller, roles),
            op,
            (Some(invoice.account_id), target),
            after,
        )
        .await
    }

    /// adjustInvoice: an adjustment line on a draft.
    pub async fn adjust(
        &self,
        caller: &str,
        id: &str,
        (amount_micros, description): (i64, &str),
    ) -> AppResult<Invoice> {
        let roles = self.staff("adjustInvoice", caller)?;
        let i = self
            .engine
            .invoices
            .adjust(parse_id(id, "invoice id")?, amount_micros, description)
            .await?;
        let extra = json!({"amount_micros": amount_micros, "description": description});
        self.audit_invoice((caller, &roles), "adjustInvoice", &i, extra)
            .await?;
        Ok(i)
    }

    /// finalizeInvoice: before its review window ends.
    pub async fn finalize(&self, caller: &str, id: &str) -> AppResult<Invoice> {
        let roles = self.staff("finalizeInvoice", caller)?;
        let i = self
            .engine
            .invoices
            .finalize_now(parse_id(id, "invoice id")?)
            .await?;
        self.audit_invoice((caller, &roles), "finalizeInvoice", &i, Value::Null)
            .await?;
        Ok(i)
    }

    /// issueCreditNote: the only correction of a finalized invoice.
    pub async fn credit_note(
        &self,
        caller: &str,
        id: &str,
        (amount_micros, reason): (i64, &str),
    ) -> AppResult<(Invoice, CreditNote)> {
        let roles = self.staff("issueCreditNote", caller)?;
        let invoice = parse_id(id, "invoice id")?;
        let (i, note) = self
            .engine
            .invoices
            .credit_note(invoice, amount_micros, reason, caller)
            .await?;
        let extra =
            json!({"credit_note": note.number, "amount_micros": amount_micros, "reason": reason});
        self.audit_invoice((caller, &roles), "issueCreditNote", &i, extra)
            .await?;
        Ok((i, note))
    }

    /// markInvoicePaid: paid outside the provider (a bank transfer).
    pub async fn mark_paid(&self, caller: &str, id: &str) -> AppResult<Invoice> {
        let roles = self.staff("markInvoicePaid", caller)?;
        let i = self
            .engine
            .invoices
            .mark_paid(parse_id(id, "invoice id")?)
            .await?;
        self.audit_invoice((caller, &roles), "markInvoicePaid", &i, Value::Null)
            .await?;
        Ok(i)
    }

    /// getDunningQueue: unpaid invoices past due, oldest first.
    pub async fn dunning(&self, caller: &str) -> AppResult<Vec<DunningEntry>> {
        self.staff("getDunningQueue", caller)?;
        self.engine.dunning.queue().await
    }

    /// The periodic pass (also runBillingCycle), as a summary.
    pub async fn cycle(&self) -> CycleSummary {
        let report = self.engine.tick().await;
        let mut s = CycleSummary::default();
        let e = &mut s.errors;
        let rated = take("rating", report.rated, e);
        let drafted = take("cycle close", report.drafted, e);
        let finalized = take("finalization", report.finalized, e);
        let pushed = take("provider push", report.pushed, e);
        let dunning = take("dunning", report.dunning, e);
        let budget_alerts = take("budgets", report.budget_alerts, e);
        take("list prices", report.list_prices, e);
        CycleSummary {
            rated,
            drafted,
            finalized,
            pushed,
            reminders: dunning.reminders,
            suspended: dunning.suspended,
            trials_ended: dunning.trials_ended,
            budget_alerts,
            errors: s.errors,
        }
    }

    /// runBillingCycle: one pass now.
    pub async fn run_cycle(&self, caller: &str) -> AppResult<CycleSummary> {
        let roles = self.staff("runBillingCycle", caller)?;
        let s = self.cycle().await;
        let after = json!({"rated": s.rated, "drafted": s.drafted, "finalized": s.finalized,
            "suspended": s.suspended, "errors": s.errors.len()});
        self.audit((caller, &roles), "runBillingCycle", (None, None), after)
            .await?;
        Ok(s)
    }

    /// rerateUsage: rate a window again (lines on invoices stay).
    pub async fn rerate(
        &self,
        caller: &str,
        account: Option<&str>,
        window: (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<u64> {
        let roles = self.staff("rerateUsage", caller)?;
        let account = optional_id(account, "account_id")?;
        let n = self.engine.rating.rerate(account, window).await?;
        let after = json!({"from": window.0, "to": window.1, "lines": n});
        self.audit((caller, &roles), "rerateUsage", (account, None), after)
            .await?;
        Ok(n)
    }

    /// getRatedUsage: rated amounts grouped.
    pub async fn rated(
        &self,
        caller: &str,
        q: &RatedQuery,
    ) -> AppResult<(RatedFilter, Vec<RatedRow>)> {
        self.staff("getRatedUsage", caller)?;
        self.engine.views.rated(q).await
    }

    /// receiveBillingWebhook: `provider` must be the configured one.
    pub async fn webhook(
        &self,
        provider: &str,
        payload: &[u8],
        signature: &str,
    ) -> AppResult<WebhookOutcome> {
        if provider != self.engine.provider() {
            return Err(AppError::not_found(
                Missing::Object("payment provider"),
                provider,
            ));
        }
        self.engine.payments.webhook(payload, signature).await
    }
}
