//! The PaymentProvider port (ADR-034): money is not ours. A provider holds
//! the customer and the payment method (no card number ever reaches our
//! stores), receives finalized invoices as documents, collects them, and
//! tells us what happened through signed webhooks. Implementations: the dev
//! FakeProvider (adapters::fake_provider) and Stripe (crates/metastore,
//! never called in dev or tests).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::invoices::{CreditNote, Invoice};
use lake_kernel::application::AppResult;

/// Who a customer is, as the provider shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomerRequest {
    pub account_id: Uuid,
    pub account_name: String,
}

/// A hosted page where an account admin adds a payment method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaymentMethodSession {
    pub url: String,
    /// A provider that attaches a method at once (the FakeProvider) says
    /// what is on file now; others report it later through a webhook.
    pub attached: Option<String>,
}

/// A finalized invoice as a document for the provider.
#[derive(Clone, Debug, PartialEq)]
pub struct InvoiceDocument<'a> {
    pub invoice: &'a Invoice,
    pub customer_ref: &'a str,
    /// Whether the customer has a payment method on file to charge.
    pub charge_automatically: bool,
}

/// What the provider made of a pushed invoice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushedInvoice {
    pub provider_invoice_id: String,
    /// The provider's hosted page for the invoice, if it has one.
    pub url: Option<String>,
    /// The provider collected it at once (a charged card, the FakeProvider).
    pub paid: bool,
}

/// A verified webhook event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderEvent {
    InvoicePaid {
        event_id: String,
        provider_invoice_id: String,
    },
    PaymentFailed {
        event_id: String,
        provider_invoice_id: String,
    },
    PaymentMethodAttached {
        event_id: String,
        customer_ref: String,
        summary: String,
    },
    /// Verified, but nothing billing acts on.
    Ignored { event_id: String, kind: String },
}

impl ProviderEvent {
    pub fn event_id(&self) -> &str {
        match self {
            ProviderEvent::InvoicePaid { event_id, .. }
            | ProviderEvent::PaymentFailed { event_id, .. }
            | ProviderEvent::PaymentMethodAttached { event_id, .. }
            | ProviderEvent::Ignored { event_id, .. } => event_id,
        }
    }

    pub fn kind(&self) -> &str {
        match self {
            ProviderEvent::InvoicePaid { .. } => "invoice_paid",
            ProviderEvent::PaymentFailed { .. } => "payment_failed",
            ProviderEvent::PaymentMethodAttached { .. } => "payment_method_attached",
            ProviderEvent::Ignored { kind, .. } => kind,
        }
    }
}

#[async_trait]
pub trait PaymentProvider: Send + Sync {
    /// The provider's name, as stored with a customer (fake, stripe).
    fn name(&self) -> &'static str;
    /// The account's customer at the provider: `existing` when set, else a
    /// new one.
    async fn ensure_customer(
        &self,
        customer: &CustomerRequest,
        existing: Option<&str>,
    ) -> AppResult<String>;
    /// A hosted page to add a payment method; the admin returns to `return_url`.
    async fn payment_method_session(
        &self,
        customer_ref: &str,
        return_url: &str,
    ) -> AppResult<PaymentMethodSession>;
    /// Push a finalized invoice for delivery and collection.
    async fn push_invoice(&self, document: &InvoiceDocument<'_>) -> AppResult<PushedInvoice>;
    /// Push a credit note against an invoice the provider holds.
    async fn push_credit_note(
        &self,
        provider_invoice_id: &str,
        note: &CreditNote,
    ) -> AppResult<String>;
    /// Verify a webhook's signature (UNAUTHENTICATED when it does not
    /// verify) and read its event.
    fn verify_webhook(
        &self,
        payload: &[u8],
        signature: &str,
        now: DateTime<Utc>,
    ) -> AppResult<ProviderEvent>;
}
