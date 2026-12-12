//! The development payment provider: no network, no money. Customers,
//! invoice ids and credit notes are derived from our own ids; the hosted
//! payment-method page is the console itself and attaches a placeholder
//! method at once; pushed invoices settle as configured.
//!
//! Webhooks verify against a shared dev secret (`Fake <secret>` in the
//! signature header) and carry a small JSON event:
//! `{"id", "type": "invoice.paid" | "invoice.payment_failed" |
//! "payment_method.attached", "invoice"?, "customer"?, "summary"?}`.
//! Without a secret every webhook is refused.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::domain::invoices::CreditNote;
use crate::ports::{
    CustomerRequest, InvoiceDocument, PaymentMethodSession, PaymentProvider, ProviderEvent,
    PushedInvoice,
};
use lake_kernel::application::{AppError, AppResult};

/// When a pushed invoice counts as paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeSettlement {
    /// Every pushed invoice is paid at once (dev default: no dunning).
    Always,
    /// Paid at once when a payment method is on file.
    WithMethod,
    /// Never paid by the provider (exercise dunning; pay through a webhook).
    Never,
}

impl FakeSettlement {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "always" => Some(FakeSettlement::Always),
            "with_method" => Some(FakeSettlement::WithMethod),
            "never" => Some(FakeSettlement::Never),
            _ => None,
        }
    }
}

/// The method the fake attaches.
pub const FAKE_METHOD: &str = "test payment method (fake provider)";

pub struct FakeProvider {
    settlement: FakeSettlement,
    webhook_secret: Option<String>,
}

impl FakeProvider {
    pub fn new(settlement: FakeSettlement, webhook_secret: Option<String>) -> Self {
        FakeProvider {
            settlement,
            webhook_secret: webhook_secret.filter(|s| !s.is_empty()),
        }
    }
}

fn refused(msg: &str) -> AppError {
    AppError::Unauthenticated(format!("UNAUTHENTICATED: {msg}"))
}

fn text(event: &Value, key: &str) -> AppResult<String> {
    event
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AppError::invalid(format!("INVALID_PARAMETER_VALUE: event has no {key}")))
}

#[async_trait]
impl PaymentProvider for FakeProvider {
    fn name(&self) -> &'static str {
        "fake"
    }

    async fn ensure_customer(
        &self,
        customer: &CustomerRequest,
        existing: Option<&str>,
    ) -> AppResult<String> {
        Ok(existing.map_or_else(
            || format!("fake_cus_{}", customer.account_id.simple()),
            str::to_string,
        ))
    }

    async fn payment_method_session(
        &self,
        customer_ref: &str,
        return_url: &str,
    ) -> AppResult<PaymentMethodSession> {
        let sep = if return_url.contains('?') { '&' } else { '?' };
        Ok(PaymentMethodSession {
            url: format!("{return_url}{sep}fake_session={customer_ref}"),
            attached: Some(FAKE_METHOD.to_string()),
        })
    }

    async fn push_invoice(&self, document: &InvoiceDocument<'_>) -> AppResult<PushedInvoice> {
        let paid = match self.settlement {
            FakeSettlement::Always => true,
            FakeSettlement::WithMethod => document.charge_automatically,
            FakeSettlement::Never => false,
        };
        Ok(PushedInvoice {
            provider_invoice_id: format!("fake_in_{}", document.invoice.id.simple()),
            url: None,
            paid,
        })
    }

    async fn push_credit_note(
        &self,
        _provider_invoice_id: &str,
        note: &CreditNote,
    ) -> AppResult<String> {
        Ok(format!("fake_cn_{}", note.id.simple()))
    }

    fn verify_webhook(
        &self,
        payload: &[u8],
        signature: &str,
        _now: DateTime<Utc>,
    ) -> AppResult<ProviderEvent> {
        let Some(secret) = &self.webhook_secret else {
            return Err(refused(
                "the fake provider takes no webhooks without a secret",
            ));
        };
        if signature.strip_prefix("Fake ") != Some(secret.as_str()) {
            return Err(refused("the webhook signature does not verify"));
        }
        let event: Value = serde_json::from_slice(payload)
            .map_err(|_| AppError::invalid("INVALID_PARAMETER_VALUE: the event is not JSON"))?;
        let event_id = text(&event, "id")?;
        let kind = text(&event, "type")?;
        Ok(match kind.as_str() {
            "invoice.paid" => ProviderEvent::InvoicePaid {
                event_id,
                provider_invoice_id: text(&event, "invoice")?,
            },
            "invoice.payment_failed" => ProviderEvent::PaymentFailed {
                event_id,
                provider_invoice_id: text(&event, "invoice")?,
            },
            "payment_method.attached" => ProviderEvent::PaymentMethodAttached {
                event_id,
                customer_ref: text(&event, "customer")?,
                summary: text(&event, "summary").unwrap_or_else(|_| FAKE_METHOD.into()),
            },
            _ => ProviderEvent::Ignored { event_id, kind },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhooks_verify_against_the_dev_secret_only() {
        let now = Utc::now();
        let body = br#"{"id":"evt_1","type":"invoice.paid","invoice":"fake_in_1"}"#;
        let none = FakeProvider::new(FakeSettlement::Never, None);
        assert!(matches!(
            none.verify_webhook(body, "Fake x", now),
            Err(AppError::Unauthenticated(_))
        ));
        let p = FakeProvider::new(FakeSettlement::Never, Some("s3".into()));
        assert!(p.verify_webhook(body, "Fake wrong", now).is_err());
        let e = p.verify_webhook(body, "Fake s3", now).unwrap();
        assert_eq!(e.event_id(), "evt_1");
        assert_eq!(e.kind(), "invoice_paid");
    }
}
