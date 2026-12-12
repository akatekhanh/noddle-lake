//! The in-memory invoice store: drafts consume rated lines, credits and
//! commitments in one step, like the Postgres transaction.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::MemBillingStore;
use crate::domain::credits::Credit;
use crate::domain::invoices::{CreditNote, Draft, Invoice, InvoiceLine};
use crate::ports::{InvoiceFilter, InvoiceStore};
use lake_kernel::application::AppResult;

#[async_trait]
impl InvoiceStore for MemBillingStore {
    async fn create_draft(&self, draft: &Draft) -> AppResult<bool> {
        let mut s = self.lock();
        let inv = &draft.invoice;
        if s.invoices
            .values()
            .any(|i| i.account_id == inv.account_id && i.period_start == inv.period_start)
        {
            return Ok(false);
        }
        for id in &draft.rated_ids {
            if let Some(r) = s.rated.get_mut(id) {
                r.invoice_id = Some(inv.id);
            }
        }
        for d in &draft.draws {
            if let Some(c) = s.credits.iter_mut().find(|c| c.id == d.credit_id) {
                c.remaining_micros -= d.amount_micros;
            }
        }
        for id in &draft.settled_commitments {
            if let Some(c) = s.commitments.iter_mut().find(|c| c.id == *id) {
                c.settled_invoice_id = Some(inv.id);
            }
        }
        s.invoices.insert(inv.id, inv.clone());
        Ok(true)
    }

    async fn invoice(&self, id: Uuid) -> AppResult<Option<Invoice>> {
        Ok(self.lock().invoices.get(&id).cloned())
    }

    async fn invoice_by_provider_id(
        &self,
        provider_invoice_id: &str,
    ) -> AppResult<Option<Invoice>> {
        let s = self.lock();
        Ok(s.invoices
            .values()
            .find(|i| i.provider_invoice_id.as_deref() == Some(provider_invoice_id))
            .cloned())
    }

    async fn invoices(&self, filter: &InvoiceFilter) -> AppResult<Vec<Invoice>> {
        let s = self.lock();
        let mut out: Vec<Invoice> = s
            .invoices
            .values()
            .filter(|i| filter.account_id.is_none_or(|a| i.account_id == a))
            .filter(|i| filter.status.is_none_or(|st| i.status == st))
            .map(|i| Invoice {
                lines: Vec::new(),
                ..i.clone()
            })
            .collect();
        out.sort_by(|a, b| {
            b.period_start
                .cmp(&a.period_start)
                .then(a.number.cmp(&b.number))
        });
        out.truncate(filter.limit.max(1));
        Ok(out)
    }

    async fn has_invoice(&self, account: Uuid, period_start: DateTime<Utc>) -> AppResult<bool> {
        let s = self.lock();
        Ok(s.invoices
            .values()
            .any(|i| i.account_id == account && i.period_start == period_start))
    }

    async fn save_invoice(
        &self,
        invoice: &Invoice,
        new_line: Option<&InvoiceLine>,
    ) -> AppResult<()> {
        let mut s = self.lock();
        let lines = s
            .invoices
            .get(&invoice.id)
            .map(|i| i.lines.clone())
            .unwrap_or_default();
        let mut saved = Invoice {
            lines,
            ..invoice.clone()
        };
        if let Some(line) = new_line {
            saved.lines.push(line.clone());
        }
        s.invoices.insert(invoice.id, saved);
        Ok(())
    }

    async fn insert_credit_note(
        &self,
        note: &CreditNote,
        invoice: &Invoice,
        account_credit: Option<&Credit>,
    ) -> AppResult<()> {
        self.save_invoice(invoice, None).await?;
        let mut s = self.lock();
        s.notes.push(note.clone());
        if let Some(c) = account_credit {
            s.credits.push(c.clone());
        }
        Ok(())
    }

    async fn save_credit_note(&self, note: &CreditNote) -> AppResult<()> {
        let mut s = self.lock();
        if let Some(n) = s.notes.iter_mut().find(|n| n.id == note.id) {
            *n = note.clone();
        }
        Ok(())
    }

    async fn credit_notes(&self, invoice: Uuid) -> AppResult<Vec<CreditNote>> {
        let s = self.lock();
        Ok(s.notes
            .iter()
            .filter(|n| n.invoice_id == invoice)
            .cloned()
            .collect())
    }

    async fn billed_between(
        &self,
        account: Uuid,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<i64> {
        let s = self.lock();
        Ok(s.invoices
            .values()
            .filter(|i| i.account_id == account && i.period_start >= from && i.period_end <= to)
            .map(|i| i.subtotal_micros)
            .sum())
    }
}
