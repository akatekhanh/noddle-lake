//! Invoices, their lines and credit notes (platform.billing_invoices and
//! friends). A draft is created in one transaction with everything it
//! consumes - rated lines marked billed, credits drawn, commitments
//! settled - so a cycle close that fails half-way leaves nothing behind.
//! The migration's triggers refuse any edit of a finalized invoice.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::billing_store::{PgBillingStore, corrupt};
use super::db_err;
use lake_billing::domain::credits::Credit;
use lake_billing::domain::invoices::{
    CreditNote, Draft, Invoice, InvoiceLine, InvoiceStatus, LineKind,
};
use lake_billing::ports::{InvoiceFilter, InvoiceStore};
use lake_kernel::application::{AppError, AppResult};

const INVOICE_COLUMNS: &str = "SELECT id, account_id, number, period_start, period_end, status, \
     currency, subtotal_micros, credits_micros, adjustments_micros, total_micros, credited_micros, \
     created_at, review_ends_at, finalized_at, due_at, paid_at, provider_invoice_id, provider_url \
     FROM platform.billing_invoices";

#[derive(sqlx::FromRow)]
struct InvoiceRow {
    id: Uuid,
    account_id: Uuid,
    number: String,
    period_start: DateTime<Utc>,
    period_end: DateTime<Utc>,
    status: String,
    currency: String,
    subtotal_micros: i64,
    credits_micros: i64,
    adjustments_micros: i64,
    total_micros: i64,
    credited_micros: i64,
    created_at: DateTime<Utc>,
    review_ends_at: DateTime<Utc>,
    finalized_at: Option<DateTime<Utc>>,
    due_at: Option<DateTime<Utc>>,
    paid_at: Option<DateTime<Utc>>,
    provider_invoice_id: Option<String>,
    provider_url: Option<String>,
}

impl InvoiceRow {
    fn into_domain(self) -> AppResult<Invoice> {
        Ok(Invoice {
            id: self.id,
            account_id: self.account_id,
            number: self.number,
            period_start: self.period_start,
            period_end: self.period_end,
            status: InvoiceStatus::parse(&self.status).map_err(|e| corrupt("invoice status", e))?,
            currency: self.currency,
            subtotal_micros: self.subtotal_micros,
            credits_micros: self.credits_micros,
            adjustments_micros: self.adjustments_micros,
            total_micros: self.total_micros,
            credited_micros: self.credited_micros,
            created_at: self.created_at,
            review_ends_at: self.review_ends_at,
            finalized_at: self.finalized_at,
            due_at: self.due_at,
            paid_at: self.paid_at,
            provider_invoice_id: self.provider_invoice_id,
            provider_url: self.provider_url,
            lines: Vec::new(),
        })
    }
}

#[derive(sqlx::FromRow)]
struct LineRow {
    id: Uuid,
    invoice_id: Uuid,
    kind: String,
    meter: Option<String>,
    product: Option<String>,
    workspace_id: Option<Uuid>,
    description: String,
    quantity: f64,
    unit: Option<String>,
    amount_micros: i64,
    credit_id: Option<Uuid>,
    commitment_id: Option<Uuid>,
}

impl LineRow {
    fn into_domain(self) -> AppResult<InvoiceLine> {
        Ok(InvoiceLine {
            id: self.id,
            invoice_id: self.invoice_id,
            kind: LineKind::parse(&self.kind).map_err(|e| corrupt("invoice line kind", e))?,
            meter: self.meter,
            product: self.product,
            workspace_id: self.workspace_id,
            description: self.description,
            quantity: self.quantity,
            unit: self.unit,
            amount_micros: self.amount_micros,
            credit_id: self.credit_id,
            commitment_id: self.commitment_id,
        })
    }
}

type NoteRow = (
    Uuid,
    Uuid,
    Uuid,
    String,
    i64,
    String,
    String,
    DateTime<Utc>,
    Option<String>,
    Option<Uuid>,
);

fn note_of(r: NoteRow) -> CreditNote {
    let (
        id,
        invoice_id,
        account_id,
        number,
        amount_micros,
        reason,
        created_by,
        created_at,
        provider_ref,
        account_credit_id,
    ) = r;
    CreditNote {
        id,
        invoice_id,
        account_id,
        number,
        amount_micros,
        reason,
        created_by,
        created_at,
        provider_ref,
        account_credit_id,
    }
}

async fn insert_line(
    tx: &mut Transaction<'static, Postgres>,
    line: &InvoiceLine,
    position: Option<i32>,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO platform.billing_invoice_lines (id, invoice_id, position, kind, meter, product, \
         workspace_id, description, quantity, unit, amount_micros, credit_id, commitment_id) \
         VALUES ($1, $2, coalesce($3, (SELECT coalesce(max(position), -1) + 1 \
         FROM platform.billing_invoice_lines WHERE invoice_id = $2)), $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
    )
    .bind(line.id)
    .bind(line.invoice_id)
    .bind(position)
    .bind(line.kind.as_str())
    .bind(line.meter.as_deref())
    .bind(line.product.as_deref())
    .bind(line.workspace_id)
    .bind(&line.description)
    .bind(line.quantity)
    .bind(line.unit.as_deref())
    .bind(line.amount_micros)
    .bind(line.credit_id)
    .bind(line.commitment_id)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

async fn insert_invoice(tx: &mut Transaction<'static, Postgres>, i: &Invoice) -> AppResult<bool> {
    let done = sqlx::query(
        "INSERT INTO platform.billing_invoices (id, account_id, number, period_start, period_end, \
         status, currency, subtotal_micros, credits_micros, adjustments_micros, total_micros, \
         credited_micros, created_at, review_ends_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) \
         ON CONFLICT (account_id, period_start) DO NOTHING",
    )
    .bind(i.id)
    .bind(i.account_id)
    .bind(&i.number)
    .bind(i.period_start)
    .bind(i.period_end)
    .bind(i.status.as_str())
    .bind(&i.currency)
    .bind(i.subtotal_micros)
    .bind(i.credits_micros)
    .bind(i.adjustments_micros)
    .bind(i.total_micros)
    .bind(i.credited_micros)
    .bind(i.created_at)
    .bind(i.review_ends_at)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(done.rows_affected() == 1)
}

async fn update_invoice(tx: &mut Transaction<'static, Postgres>, i: &Invoice) -> AppResult<()> {
    sqlx::query(
        "UPDATE platform.billing_invoices SET status = $2, adjustments_micros = $3, total_micros = $4, \
         credited_micros = $5, finalized_at = $6, due_at = $7, paid_at = $8, \
         provider_invoice_id = $9, provider_url = $10 WHERE id = $1",
    )
    .bind(i.id)
    .bind(i.status.as_str())
    .bind(i.adjustments_micros)
    .bind(i.total_micros)
    .bind(i.credited_micros)
    .bind(i.finalized_at)
    .bind(i.due_at)
    .bind(i.paid_at)
    .bind(i.provider_invoice_id.as_deref())
    .bind(i.provider_url.as_deref())
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

fn lost_race(what: &str) -> AppError {
    AppError::CommitConflict(format!(
        "COMMIT_CONFLICT: {what} changed while the invoice was drafted; the next pass retries"
    ))
}

/// Mark the draft's rated lines billed, draw its credits and settle its
/// commitments; every row must still be as the draft saw it.
async fn consume(tx: &mut Transaction<'static, Postgres>, draft: &Draft) -> AppResult<()> {
    let id = draft.invoice.id;
    let marked = sqlx::query(
        "UPDATE platform.billing_rated_usage SET invoice_id = $1 \
         WHERE usage_record_id = ANY($2) AND invoice_id IS NULL",
    )
    .bind(id)
    .bind(&draft.rated_ids)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    if marked.rows_affected() != draft.rated_ids.len() as u64 {
        return Err(lost_race("rated usage"));
    }
    for d in &draft.draws {
        let drawn = sqlx::query(
            "UPDATE platform.billing_credits SET remaining_micros = remaining_micros - $2 \
             WHERE id = $1 AND remaining_micros >= $2",
        )
        .bind(d.credit_id)
        .bind(d.amount_micros)
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
        if drawn.rows_affected() != 1 {
            return Err(lost_race("a credit"));
        }
    }
    sqlx::query(
        "UPDATE platform.billing_commitments SET settled_invoice_id = $1 \
         WHERE id = ANY($2) AND settled_invoice_id IS NULL",
    )
    .bind(id)
    .bind(&draft.settled_commitments)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

#[async_trait]
impl InvoiceStore for PgBillingStore {
    async fn create_draft(&self, draft: &Draft) -> AppResult<bool> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        if !insert_invoice(&mut tx, &draft.invoice).await? {
            return Ok(false);
        }
        for (n, line) in draft.invoice.lines.iter().enumerate() {
            let position = i32::try_from(n).map_err(|_| AppError::internal("too many lines"))?;
            insert_line(&mut tx, line, Some(position)).await?;
        }
        consume(&mut tx, draft).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(true)
    }

    async fn invoice(&self, id: Uuid) -> AppResult<Option<Invoice>> {
        let row: Option<InvoiceRow> = sqlx::query_as(&format!("{INVOICE_COLUMNS} WHERE id = $1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let mut invoice = row.into_domain()?;
        let lines: Vec<LineRow> = sqlx::query_as(
            "SELECT id, invoice_id, kind, meter, product, workspace_id, description, quantity, unit, \
             amount_micros, credit_id, commitment_id FROM platform.billing_invoice_lines \
             WHERE invoice_id = $1 ORDER BY position",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        invoice.lines = lines
            .into_iter()
            .map(LineRow::into_domain)
            .collect::<AppResult<_>>()?;
        Ok(Some(invoice))
    }

    async fn invoice_by_provider_id(
        &self,
        provider_invoice_id: &str,
    ) -> AppResult<Option<Invoice>> {
        let id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM platform.billing_invoices WHERE provider_invoice_id = $1",
        )
        .bind(provider_invoice_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        match id {
            Some(id) => self.invoice(id).await,
            None => Ok(None),
        }
    }

    async fn invoices(&self, filter: &InvoiceFilter) -> AppResult<Vec<Invoice>> {
        let rows: Vec<InvoiceRow> = sqlx::query_as(&format!(
            "{INVOICE_COLUMNS} WHERE ($1::uuid IS NULL OR account_id = $1) \
             AND ($2::text IS NULL OR status = $2) ORDER BY period_start DESC, number LIMIT $3"
        ))
        .bind(filter.account_id)
        .bind(filter.status.map(InvoiceStatus::as_str))
        .bind(i64::try_from(filter.limit.max(1)).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(InvoiceRow::into_domain).collect()
    }

    async fn has_invoice(&self, account: Uuid, period_start: DateTime<Utc>) -> AppResult<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM platform.billing_invoices \
             WHERE account_id = $1 AND period_start = $2)",
        )
        .bind(account)
        .bind(period_start)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)
    }

    async fn save_invoice(
        &self,
        invoice: &Invoice,
        new_line: Option<&InvoiceLine>,
    ) -> AppResult<()> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        if let Some(line) = new_line {
            insert_line(&mut tx, line, None).await?;
        }
        update_invoice(&mut tx, invoice).await?;
        tx.commit().await.map_err(db_err)
    }

    async fn insert_credit_note(
        &self,
        note: &CreditNote,
        invoice: &Invoice,
        account_credit: Option<&Credit>,
    ) -> AppResult<()> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        if let Some(c) = account_credit {
            super::billing_accounts::insert_credit(&mut tx, c).await?;
        }
        sqlx::query(
            "INSERT INTO platform.billing_credit_notes (id, invoice_id, account_id, number, \
             amount_micros, reason, created_by, created_at, provider_ref, account_credit_id) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(note.id)
        .bind(note.invoice_id)
        .bind(note.account_id)
        .bind(&note.number)
        .bind(note.amount_micros)
        .bind(&note.reason)
        .bind(&note.created_by)
        .bind(note.created_at)
        .bind(note.provider_ref.as_deref())
        .bind(note.account_credit_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        update_invoice(&mut tx, invoice).await?;
        tx.commit().await.map_err(db_err)
    }

    async fn save_credit_note(&self, note: &CreditNote) -> AppResult<()> {
        sqlx::query("UPDATE platform.billing_credit_notes SET provider_ref = $2 WHERE id = $1")
            .bind(note.id)
            .bind(note.provider_ref.as_deref())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn credit_notes(&self, invoice: Uuid) -> AppResult<Vec<CreditNote>> {
        let rows: Vec<NoteRow> = sqlx::query_as(
            "SELECT id, invoice_id, account_id, number, amount_micros, reason, created_by, created_at, \
             provider_ref, account_credit_id FROM platform.billing_credit_notes \
             WHERE invoice_id = $1 ORDER BY created_at",
        )
        .bind(invoice)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(note_of).collect())
    }

    async fn billed_between(
        &self,
        account: Uuid,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<i64> {
        sqlx::query_scalar(
            "SELECT coalesce(sum(subtotal_micros), 0)::bigint FROM platform.billing_invoices \
             WHERE account_id = $1 AND period_start >= $2 AND period_end <= $3",
        )
        .bind(account)
        .bind(from)
        .bind(to)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)
    }
}
