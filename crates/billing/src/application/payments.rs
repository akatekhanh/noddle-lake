//! Payment through the provider: the customer, the hosted payment-method
//! page, pushing finalized invoices, and the provider's webhooks (verified,
//! deduplicated by event id, then applied).

use std::sync::Arc;

use uuid::Uuid;

use super::Ctx;
use super::dunning::after_payment;
use crate::domain::alerts::{Alert, AlertKind, Severity};
use crate::domain::invoices::Invoice;
use crate::domain::profile::BillingProfile;
use crate::ports::{CustomerRequest, InvoiceDocument, PaymentMethodSession, ProviderEvent};
use lake_kernel::application::AppResult;

/// What a webhook did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebhookOutcome {
    Applied,
    /// The event id was seen before.
    Duplicate,
    /// Verified, but about nothing billing knows.
    Ignored,
}

impl WebhookOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            WebhookOutcome::Applied => "applied",
            WebhookOutcome::Duplicate => "duplicate",
            WebhookOutcome::Ignored => "ignored",
        }
    }
}

#[derive(Clone)]
pub struct PaymentService {
    ctx: Arc<Ctx>,
}

impl PaymentService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        PaymentService { ctx }
    }

    pub fn provider(&self) -> &'static str {
        self.ctx.provider.name()
    }

    /// The account's profile with its customer at the provider.
    async fn customer(&self, account: Uuid) -> AppResult<(BillingProfile, String)> {
        let directory_entry = self.ctx.account(account).await?;
        let mut profile = self.ctx.profile(account).await?;
        let provider = self.ctx.provider.name();
        let request = CustomerRequest {
            account_id: account,
            account_name: directory_entry.name,
        };
        let existing = profile.customer_at(provider).map(str::to_string);
        let reference = self
            .ctx
            .provider
            .ensure_customer(&request, existing.as_deref())
            .await?;
        if existing.as_deref() != Some(reference.as_str()) {
            profile.provider = Some(provider.to_string());
            profile.customer_ref = Some(reference.clone());
            profile.payment_method = None;
            profile.updated_at = self.ctx.now();
            self.ctx.store.save_profile(&profile).await?;
        }
        Ok((profile, reference))
    }

    /// createPaymentMethodSession (ACCOUNT_ADMIN): the provider's hosted
    /// page; the admin comes back to the console's billing area.
    pub async fn payment_method_session(&self, account: Uuid) -> AppResult<PaymentMethodSession> {
        let (mut profile, customer) = self.customer(account).await?;
        let return_url = format!(
            "{}/account/billing?tab=payment",
            self.ctx.settings.console_url.trim_end_matches('/')
        );
        let session = self
            .ctx
            .provider
            .payment_method_session(&customer, &return_url)
            .await?;
        if let Some(summary) = &session.attached {
            profile.payment_method = Some(summary.clone());
            profile.payment_method_at = Some(self.ctx.now());
            profile.updated_at = self.ctx.now();
            self.ctx.store.save_profile(&profile).await?;
        }
        Ok(session)
    }

    /// Push a finalized invoice; a provider that collects at once marks it paid.
    pub(crate) async fn push(&self, invoice: &mut Invoice) -> AppResult<()> {
        let (profile, customer) = self.customer(invoice.account_id).await?;
        let document = InvoiceDocument {
            invoice,
            customer_ref: &customer,
            charge_automatically: profile.payment_method.is_some(),
        };
        let pushed = self.ctx.provider.push_invoice(&document).await?;
        invoice.provider_invoice_id = Some(pushed.provider_invoice_id);
        invoice.provider_url = pushed.url;
        if pushed.paid && invoice.status.unpaid() {
            invoice.mark_paid(self.ctx.now())?;
        }
        Ok(())
    }

    /// receiveBillingWebhook: UNAUTHENTICATED unless the signature verifies.
    pub async fn webhook(&self, payload: &[u8], signature: &str) -> AppResult<WebhookOutcome> {
        let now = self.ctx.now();
        let event = self.ctx.provider.verify_webhook(payload, signature, now)?;
        let provider = self.ctx.provider.name();
        let fresh = self
            .ctx
            .store
            .record_webhook(provider, event.event_id(), event.kind(), now)
            .await?;
        if !fresh {
            return Ok(WebhookOutcome::Duplicate);
        }
        match event {
            ProviderEvent::InvoicePaid {
                provider_invoice_id,
                ..
            } => self.invoice_paid(&provider_invoice_id).await,
            ProviderEvent::PaymentFailed {
                provider_invoice_id,
                ..
            } => self.payment_failed(&provider_invoice_id).await,
            ProviderEvent::PaymentMethodAttached {
                customer_ref,
                summary,
                ..
            } => self.method_attached(&customer_ref, summary).await,
            ProviderEvent::Ignored { .. } => Ok(WebhookOutcome::Ignored),
        }
    }

    async fn invoice_paid(&self, provider_invoice_id: &str) -> AppResult<WebhookOutcome> {
        let store = &self.ctx.store;
        let Some(mut invoice) = store.invoice_by_provider_id(provider_invoice_id).await? else {
            return Ok(WebhookOutcome::Ignored);
        };
        if !invoice.status.unpaid() {
            return Ok(WebhookOutcome::Ignored);
        }
        invoice.mark_paid(self.ctx.now())?;
        store.save_invoice(&invoice, None).await?;
        after_payment(&self.ctx, invoice.account_id).await?;
        Ok(WebhookOutcome::Applied)
    }

    async fn payment_failed(&self, provider_invoice_id: &str) -> AppResult<WebhookOutcome> {
        let store = &self.ctx.store;
        let Some(invoice) = store.invoice_by_provider_id(provider_invoice_id).await? else {
            return Ok(WebhookOutcome::Ignored);
        };
        let alert = Alert {
            id: self.ctx.new_id(),
            account_id: invoice.account_id,
            kind: AlertKind::Payment,
            severity: Severity::Warning,
            message: format!(
                "Payment of invoice {} failed. Check the payment method on file.",
                invoice.number
            ),
            dedupe_key: format!(
                "payment_failed:{}:{}",
                invoice.id,
                self.ctx.now().timestamp()
            ),
            created_at: self.ctx.now(),
        };
        store.insert_alert(&alert).await?;
        Ok(WebhookOutcome::Applied)
    }

    async fn method_attached(
        &self,
        customer_ref: &str,
        summary: String,
    ) -> AppResult<WebhookOutcome> {
        let store = &self.ctx.store;
        let provider = self.ctx.provider.name();
        let Some(mut profile) = store.profile_by_customer(provider, customer_ref).await? else {
            return Ok(WebhookOutcome::Ignored);
        };
        profile.payment_method = Some(summary);
        profile.payment_method_at = Some(self.ctx.now());
        profile.updated_at = self.ctx.now();
        store.save_profile(&profile).await?;
        Ok(WebhookOutcome::Applied)
    }
}
