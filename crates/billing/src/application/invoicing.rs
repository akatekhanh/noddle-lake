//! Monthly invoices: the cycle close drafts each account's invoice, the
//! review window ends in finalization and a push to the provider, and a
//! finalized invoice changes only by payment or credit notes.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::dunning::after_payment;
use super::prices::implied_plan;
use super::{Ctx, precondition};
use crate::domain::credits::{Credit, CreditKind};
use crate::domain::invoices::{
    CreditNote, Draft, DraftInput, Invoice, InvoiceStatus, build_draft, closed_cycle,
};
use crate::domain::plans::plan_at;
use crate::domain::price_book::{MonthlyFee, version_at};
use crate::ports::{AccountState, BillableAccount, InvoiceFilter};
use lake_kernel::application::{AppError, AppResult, Missing};

/// Most invoices one listing returns.
pub const MAX_INVOICES: usize = 500;
/// How long the credit a note on a paid invoice becomes lasts.
pub const NOTE_CREDIT_DAYS: i64 = 365;

type Period = (DateTime<Utc>, DateTime<Utc>);

#[derive(Clone)]
pub struct InvoiceService {
    ctx: Arc<Ctx>,
}

impl InvoiceService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        InvoiceService { ctx }
    }

    async fn load(&self, id: Uuid) -> AppResult<Invoice> {
        self.ctx
            .store
            .invoice(id)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Object("invoice"), id))
    }

    /// One invoice with its lines and credit notes.
    pub async fn get(&self, id: Uuid) -> AppResult<(Invoice, Vec<CreditNote>)> {
        let invoice = self.load(id).await?;
        let notes = self.ctx.store.credit_notes(id).await?;
        Ok((invoice, notes))
    }

    /// Invoices, newest period first.
    pub async fn list(
        &self,
        account: Option<Uuid>,
        status: Option<InvoiceStatus>,
    ) -> AppResult<Vec<Invoice>> {
        let filter = InvoiceFilter {
            account_id: account,
            status,
            limit: MAX_INVOICES,
        };
        self.ctx.store.invoices(&filter).await
    }

    /// Close the last cycle: a draft for every account that has none for
    /// it and something to bill. Returns how many were drafted.
    pub async fn close(&self) -> AppResult<usize> {
        let now = self.ctx.now();
        let period = closed_cycle(now, Duration::hours(self.ctx.settings.close_lag_hours));
        let mut drafted = 0;
        for account in self.ctx.accounts.accounts().await? {
            if self.ctx.store.has_invoice(account.id, period.0).await? {
                continue;
            }
            if let Some(draft) = self.draft_for(&account, period).await?
                && self.ctx.store.create_draft(&draft).await?
            {
                drafted += 1;
            }
        }
        Ok(drafted)
    }

    /// The currency and monthly fees of the account's book in force at
    /// the cycle's start (no fees once the account is deleted).
    async fn book_terms(
        &self,
        account: &BillableAccount,
        period: Period,
    ) -> AppResult<(String, Vec<MonthlyFee>)> {
        let history = self.ctx.store.plan_history(Some(account.id)).await?;
        let implied = implied_plan(account);
        let plan = plan_at(&history, &implied, period.0);
        let versions = self.ctx.store.price_versions().await?;
        let Some(version) = version_at(&versions, &plan.book, account.mode, period.0) else {
            return Ok((self.ctx.settings.default_currency.clone(), Vec::new()));
        };
        let fees = if account.state == AccountState::Deleted {
            Vec::new()
        } else {
            version.monthly_fees.clone()
        };
        Ok((version.currency.clone(), fees))
    }

    /// Minimum commitments ending in the cycle with what they fall short,
    /// counting this cycle's charges (`subtotal`).
    async fn shortfalls(
        &self,
        account: Uuid,
        period: Period,
        subtotal: i64,
    ) -> AppResult<Vec<(Uuid, i64)>> {
        let mut out = Vec::new();
        for c in self.ctx.store.commitments(Some(account)).await? {
            if !c.due_in(period) {
                continue;
            }
            let billed = self
                .ctx
                .store
                .billed_between(account, (c.starts_at, c.ends_at))
                .await?;
            let short = c.shortfall(billed + subtotal);
            if short > 0 {
                out.push((c.id, short));
            }
        }
        Ok(out)
    }

    async fn draft_for(
        &self,
        account: &BillableAccount,
        period: Period,
    ) -> AppResult<Option<Draft>> {
        let rated = self.ctx.store.unbilled(account.id, period.1).await?;
        let (currency, fees) = self.book_terms(account, period).await?;
        let credits = self.ctx.store.credits(Some(account.id)).await?;
        let mut input = DraftInput {
            invoice_id: self.ctx.new_id(),
            account_id: account.id,
            period,
            currency: &currency,
            rated: &rated,
            fees: &fees,
            shortfalls: &[],
            credits: &[],
            review_days: self.ctx.settings.review_days,
            now: self.ctx.now(),
        };
        let charges = build_draft(&input).map_or(0, |d| d.invoice.subtotal_micros);
        let shortfalls = self.shortfalls(account.id, period, charges).await?;
        input.shortfalls = &shortfalls;
        input.credits = &credits;
        Ok(build_draft(&input))
    }

    /// Finalize every draft past its review window; returns how many.
    pub async fn finalize_due(&self) -> AppResult<usize> {
        let now = self.ctx.now();
        let mut done = 0;
        for draft in self.list(None, Some(InvoiceStatus::Draft)).await? {
            if draft.ready_to_finalize(now) {
                self.finalize_one(draft).await?;
                done += 1;
            }
        }
        Ok(done)
    }

    /// finalizeInvoice (BILLING_ADMIN): end the review window now.
    pub async fn finalize_now(&self, id: Uuid) -> AppResult<Invoice> {
        let invoice = self.load(id).await?;
        self.finalize_one(invoice).await
    }

    async fn finalize_one(&self, mut invoice: Invoice) -> AppResult<Invoice> {
        let terms = self.ctx.settings.payment_terms_days;
        invoice
            .finalize(self.ctx.now(), terms)
            .map_err(precondition)?;
        self.ctx.store.save_invoice(&invoice, None).await?;
        if invoice.status.unpaid() {
            self.push(&mut invoice).await;
        }
        Ok(invoice)
    }

    /// Hand an unpaid invoice to the provider and save what it made of it.
    async fn try_push(&self, invoice: &mut Invoice) -> AppResult<()> {
        let payments = super::payments::PaymentService::new(self.ctx.clone());
        payments.push(invoice).await?;
        self.ctx.store.save_invoice(invoice, None).await?;
        if invoice.status == InvoiceStatus::Paid {
            after_payment(&self.ctx, invoice.account_id).await?;
        }
        Ok(())
    }

    /// try_push; a failure is logged and the next pass retries
    /// (push_pending).
    async fn push(&self, invoice: &mut Invoice) {
        if let Err(e) = self.try_push(invoice).await {
            tracing::warn!("pushing invoice {}: {e}", invoice.number);
        }
    }

    /// Unpaid invoices the provider has not received yet; returns how many
    /// were pushed now.
    pub async fn push_pending(&self) -> AppResult<usize> {
        let mut done = 0;
        for status in [InvoiceStatus::Open, InvoiceStatus::PastDue] {
            for mut invoice in self.list(None, Some(status)).await? {
                if invoice.provider_invoice_id.is_some() {
                    continue;
                }
                self.push(&mut invoice).await;
                done += usize::from(invoice.provider_invoice_id.is_some());
            }
        }
        Ok(done)
    }

    /// adjustInvoice (BILLING_ADMIN): a signed line on a draft.
    pub async fn adjust(
        &self,
        id: Uuid,
        amount_micros: i64,
        description: &str,
    ) -> AppResult<Invoice> {
        let mut invoice = self.load(id).await?;
        let line = invoice
            .adjust(self.ctx.new_id(), amount_micros, description)
            .map_err(|e| match invoice.status {
                InvoiceStatus::Draft => AppError::from(e),
                _ => precondition(e),
            })?;
        self.ctx.store.save_invoice(&invoice, Some(&line)).await?;
        Ok(invoice)
    }

    /// markInvoicePaid (BILLING_ADMIN): paid outside the provider (a wire).
    pub async fn mark_paid(&self, id: Uuid) -> AppResult<Invoice> {
        let mut invoice = self.load(id).await?;
        invoice.mark_paid(self.ctx.now()).map_err(precondition)?;
        self.ctx.store.save_invoice(&invoice, None).await?;
        after_payment(&self.ctx, invoice.account_id).await?;
        Ok(invoice)
    }

    /// issueCreditNote (BILLING_ADMIN): correct a finalized invoice. On an
    /// unpaid invoice it lowers what is due; on a paid one it becomes an
    /// account credit for later invoices.
    pub async fn credit_note(
        &self,
        id: Uuid,
        amount_micros: i64,
        reason: &str,
        by: &str,
    ) -> AppResult<(Invoice, CreditNote)> {
        let mut invoice = self.load(id).await?;
        let count = self.ctx.store.credit_notes(id).await?.len();
        let number = format!("{}-CN{}", invoice.number, count + 1);
        let now = self.ctx.now();
        let correction = invoice
            .credit_note(
                (self.ctx.new_id(), number),
                amount_micros,
                reason,
                (by, now),
            )
            .map_err(|e| match invoice.status {
                InvoiceStatus::Draft => precondition(e),
                _ => AppError::from(e),
            })?;
        let mut note = correction.note;
        let credit = correction.to_account_credit.then(|| Credit {
            id: self.ctx.new_id(),
            account_id: invoice.account_id,
            kind: CreditKind::CreditNote,
            amount_micros,
            remaining_micros: amount_micros,
            starts_at: now,
            expires_at: now + Duration::days(NOTE_CREDIT_DAYS),
            reason: format!("credit note {}", note.number),
            granted_by: by.to_string(),
            granted_at: now,
            commitment_id: None,
        });
        note.account_credit_id = credit.as_ref().map(|c| c.id);
        let store = &self.ctx.store;
        store
            .insert_credit_note(&note, &invoice, credit.as_ref())
            .await?;
        self.push_note(&invoice, &mut note).await;
        if invoice.status == InvoiceStatus::Paid {
            after_payment(&self.ctx, invoice.account_id).await?;
        }
        Ok((invoice, note))
    }

    async fn try_push_note(&self, provider_id: &str, note: &mut CreditNote) -> AppResult<()> {
        let reference = self
            .ctx
            .provider
            .push_credit_note(provider_id, note)
            .await?;
        note.provider_ref = Some(reference);
        self.ctx.store.save_credit_note(note).await
    }

    /// Hand a credit note to the provider when it holds the invoice; a
    /// failure is logged.
    async fn push_note(&self, invoice: &Invoice, note: &mut CreditNote) {
        let Some(provider_id) = invoice.provider_invoice_id.as_deref() else {
            return;
        };
        if let Err(e) = self.try_push_note(provider_id, note).await {
            tracing::warn!("pushing credit note {}: {e}", note.number);
        }
    }
}
