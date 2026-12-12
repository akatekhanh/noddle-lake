//! Stripe behind the PaymentProvider port (ADR-034). Stripe holds the
//! customer and the payment method; we push each finalized invoice as a
//! document (one invoice item per line) and Stripe collects it, reporting
//! back through signed webhooks.
//!
//! Keys come from the environment only (STRIPE_SECRET_KEY,
//! STRIPE_WEBHOOK_SECRET; adapters::billing_config). Every write sends an
//! Idempotency-Key derived from our own ids, so a retried push never
//! duplicates a customer, an invoice or a credit note.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;

use super::stripe_webhook;
use lake_billing::domain::invoices::{CreditNote, Invoice};
use lake_billing::domain::money::to_cents;
use lake_billing::ports::{
    CustomerRequest, InvoiceDocument, PaymentMethodSession, PaymentProvider, ProviderEvent,
    PushedInvoice,
};
use lake_kernel::application::{AppError, AppResult};

const API: &str = "https://api.stripe.com/v1";

/// Stripe's keys; never logged (no Debug).
pub struct StripeKeys {
    pub secret_key: String,
    pub webhook_secret: String,
}

pub struct StripeProvider {
    http: reqwest::Client,
    keys: StripeKeys,
    /// Days to pay an invoice sent without a method on file.
    terms_days: i64,
}

type Form = Vec<(String, String)>;

fn field(k: &str, v: impl ToString) -> (String, String) {
    (k.to_string(), v.to_string())
}

impl StripeProvider {
    pub fn new(keys: StripeKeys, terms_days: i64) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()?;
        Ok(StripeProvider {
            http,
            keys,
            terms_days,
        })
    }

    async fn post(&self, path: &str, idempotency: &str, form: &Form) -> AppResult<Value> {
        let response = self
            .http
            .post(format!("{API}{path}"))
            .bearer_auth(&self.keys.secret_key)
            .header("Idempotency-Key", idempotency)
            .form(form)
            .send()
            .await
            .map_err(|e| AppError::unavailable(format!("stripe: {e}")))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|e| AppError::unavailable(format!("stripe: unreadable response: {e}")))?;
        if !status.is_success() {
            let message = body
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("no message");
            return Err(AppError::unavailable(format!(
                "stripe {path}: {status}: {message}"
            )));
        }
        Ok(body)
    }

    async fn add_lines(&self, invoice: &Invoice, customer: &str, stripe_id: &str) -> AppResult<()> {
        for line in &invoice.lines {
            let form = vec![
                field("customer", customer),
                field("invoice", stripe_id),
                field("currency", &invoice.currency),
                field("amount", to_cents(line.amount_micros)),
                field("description", &line.description),
                field("metadata[line_id]", line.id),
            ];
            self.post("/invoiceitems", &format!("line-{}", line.id), &form)
                .await?;
        }
        Ok(())
    }
}

fn id_of(body: &Value) -> AppResult<String> {
    body.get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AppError::unavailable("stripe: the response has no id"))
}

fn invoice_form(document: &InvoiceDocument<'_>, terms_days: i64) -> Form {
    let invoice = document.invoice;
    let mut form = vec![
        field("customer", document.customer_ref),
        field("currency", &invoice.currency),
        field("auto_advance", "true"),
        field("pending_invoice_items_behavior", "exclude"),
        field("metadata[invoice_id]", invoice.id),
        field("metadata[number]", &invoice.number),
        field("description", format!("Invoice {}", invoice.number)),
    ];
    if document.charge_automatically {
        form.push(field("collection_method", "charge_automatically"));
    } else {
        form.push(field("collection_method", "send_invoice"));
        form.push(field("days_until_due", terms_days.max(1)));
    }
    form
}

#[async_trait]
impl PaymentProvider for StripeProvider {
    fn name(&self) -> &'static str {
        "stripe"
    }

    async fn ensure_customer(
        &self,
        customer: &CustomerRequest,
        existing: Option<&str>,
    ) -> AppResult<String> {
        if let Some(existing) = existing {
            return Ok(existing.to_string());
        }
        let form = vec![
            field("name", &customer.account_name),
            field("metadata[account_id]", customer.account_id),
        ];
        let key = format!("customer-{}", customer.account_id);
        id_of(&self.post("/customers", &key, &form).await?)
    }

    async fn payment_method_session(
        &self,
        customer_ref: &str,
        return_url: &str,
    ) -> AppResult<PaymentMethodSession> {
        let form = vec![
            field("mode", "setup"),
            field("customer", customer_ref),
            field("payment_method_types[0]", "card"),
            field("success_url", return_url),
            field("cancel_url", return_url),
        ];
        let key = format!("setup-{customer_ref}-{}", Utc::now().timestamp() / 60);
        let body = self.post("/checkout/sessions", &key, &form).await?;
        let url = body
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::unavailable("stripe: the session has no url"))?;
        Ok(PaymentMethodSession {
            url: url.to_string(),
            attached: None,
        })
    }

    async fn push_invoice(&self, document: &InvoiceDocument<'_>) -> AppResult<PushedInvoice> {
        let invoice = document.invoice;
        let form = invoice_form(document, self.terms_days);
        let created = self
            .post("/invoices", &format!("invoice-{}", invoice.id), &form)
            .await?;
        let stripe_id = id_of(&created)?;
        self.add_lines(invoice, document.customer_ref, &stripe_id)
            .await?;
        let finalized = self
            .post(
                &format!("/invoices/{stripe_id}/finalize"),
                &format!("finalize-{}", invoice.id),
                &Vec::new(),
            )
            .await?;
        Ok(PushedInvoice {
            provider_invoice_id: stripe_id,
            url: finalized
                .get("hosted_invoice_url")
                .and_then(Value::as_str)
                .map(str::to_string),
            paid: finalized.get("status").and_then(Value::as_str) == Some("paid"),
        })
    }

    async fn push_credit_note(
        &self,
        provider_invoice_id: &str,
        note: &CreditNote,
    ) -> AppResult<String> {
        let form = vec![
            field("invoice", provider_invoice_id),
            field("amount", to_cents(note.amount_micros)),
            field("memo", &note.reason),
            field("metadata[credit_note_id]", note.id),
        ];
        let key = format!("credit-note-{}", note.id);
        id_of(&self.post("/credit_notes", &key, &form).await?)
    }

    fn verify_webhook(
        &self,
        payload: &[u8],
        signature: &str,
        now: DateTime<Utc>,
    ) -> AppResult<ProviderEvent> {
        stripe_webhook::verify(&self.keys.webhook_secret, payload, signature, now)?;
        stripe_webhook::event(payload)
    }
}
