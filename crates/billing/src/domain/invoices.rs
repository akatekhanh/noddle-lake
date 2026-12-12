//! Monthly invoices (platform_operations.billing): each account has a
//! monthly cycle in UTC. At close its unbilled rated usage becomes a draft
//! invoice - line items per meter, product and workspace, monthly fees,
//! a minimum commitment's shortfall, credits drawn oldest expiry first -
//! that is finalized after a review window. A finalized invoice is never
//! edited: corrections are credit notes.

use chrono::{DateTime, Datelike, Duration, TimeZone, Utc};
use uuid::Uuid;

use super::money::{MICROS_PER_CENT, format};
use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

/// `[start, end)` of the UTC month `t` falls in.
pub fn cycle_of(t: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let start = month_start(t.year(), t.month());
    let end = if t.month() == 12 {
        month_start(t.year() + 1, 1)
    } else {
        month_start(t.year(), t.month() + 1)
    };
    (start, end)
}

fn month_start(year: i32, month: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// The latest cycle that ended at least `lag` before `now`.
pub fn closed_cycle(now: DateTime<Utc>, lag: Duration) -> (DateTime<Utc>, DateTime<Utc>) {
    let (current, _) = cycle_of(now - lag);
    cycle_of(current - Duration::seconds(1))
}

/// Whether `micros` is a whole number of cents.
pub fn whole_cents(name: &str, micros: i64) -> Result<i64, DomainError> {
    if micros % MICROS_PER_CENT != 0 {
        return Err(invalid(format!(
            "{name} must be a whole number of cents ({MICROS_PER_CENT} micros)"
        )));
    }
    Ok(micros)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InvoiceStatus {
    /// In its review window; adjustments allowed.
    Draft,
    /// Finalized, sent through the provider, not paid yet.
    Open,
    /// Unpaid after its due date (dunning).
    PastDue,
    Paid,
}

impl InvoiceStatus {
    pub const ALL: [InvoiceStatus; 4] = [
        InvoiceStatus::Draft,
        InvoiceStatus::Open,
        InvoiceStatus::PastDue,
        InvoiceStatus::Paid,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            InvoiceStatus::Draft => "draft",
            InvoiceStatus::Open => "open",
            InvoiceStatus::PastDue => "past_due",
            InvoiceStatus::Paid => "paid",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        InvoiceStatus::ALL
            .into_iter()
            .find(|s| s.as_str() == raw.trim())
            .ok_or_else(|| invalid(format!("{raw:?} is not an invoice status")))
    }

    /// Finalized and still owing.
    pub fn unpaid(self) -> bool {
        matches!(self, InvoiceStatus::Open | InvoiceStatus::PastDue)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LineKind {
    Usage,
    Fee,
    CommitmentShortfall,
    Credit,
    Adjustment,
}

impl LineKind {
    pub const ALL: [LineKind; 5] = [
        LineKind::Usage,
        LineKind::Fee,
        LineKind::CommitmentShortfall,
        LineKind::Credit,
        LineKind::Adjustment,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LineKind::Usage => "usage",
            LineKind::Fee => "fee",
            LineKind::CommitmentShortfall => "commitment_shortfall",
            LineKind::Credit => "credit",
            LineKind::Adjustment => "adjustment",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        LineKind::ALL
            .into_iter()
            .find(|k| k.as_str() == raw)
            .ok_or_else(|| invalid(format!("{raw:?} is not an invoice line kind")))
    }
}

/// One line item.
#[derive(Clone, Debug, PartialEq)]
pub struct InvoiceLine {
    pub id: Uuid,
    pub invoice_id: Uuid,
    pub kind: LineKind,
    pub meter: Option<String>,
    pub product: Option<String>,
    pub workspace_id: Option<Uuid>,
    pub description: String,
    pub quantity: f64,
    pub unit: Option<String>,
    /// Whole cents; negative for credits and downward adjustments.
    pub amount_micros: i64,
    pub credit_id: Option<Uuid>,
    pub commitment_id: Option<Uuid>,
}

impl InvoiceLine {
    fn bare(id: Uuid, invoice_id: Uuid, kind: LineKind, description: String, amount: i64) -> Self {
        InvoiceLine {
            id,
            invoice_id,
            kind,
            meter: None,
            product: None,
            workspace_id: None,
            description,
            quantity: 0.0,
            unit: None,
            amount_micros: amount,
            credit_id: None,
            commitment_id: None,
        }
    }
}

/// One invoice; `lines` are loaded with it when asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Invoice {
    pub id: Uuid,
    pub account_id: Uuid,
    pub number: String,
    pub period_start: DateTime<Utc>,
    pub period_end: DateTime<Utc>,
    pub status: InvoiceStatus,
    pub currency: String,
    /// Usage, fees and shortfall.
    pub subtotal_micros: i64,
    /// Drawn from credits (positive).
    pub credits_micros: i64,
    /// Staff adjustments made while it was a draft (signed).
    pub adjustments_micros: i64,
    /// What the account owes before credit notes.
    pub total_micros: i64,
    /// Credit notes issued against it.
    pub credited_micros: i64,
    pub created_at: DateTime<Utc>,
    pub review_ends_at: DateTime<Utc>,
    pub finalized_at: Option<DateTime<Utc>>,
    pub due_at: Option<DateTime<Utc>>,
    pub paid_at: Option<DateTime<Utc>>,
    pub provider_invoice_id: Option<String>,
    pub provider_url: Option<String>,
    pub lines: Vec<InvoiceLine>,
}

/// The number of an account's invoice for a cycle: NL-YYYYMM-<account>.
pub fn invoice_number(account_id: Uuid, period_start: DateTime<Utc>) -> String {
    let account = account_id.simple().to_string();
    format!(
        "NL-{}-{}",
        period_start.format("%Y%m"),
        account[..8].to_ascii_uppercase()
    )
}

impl Invoice {
    fn retotal(&mut self) {
        self.total_micros =
            (self.subtotal_micros - self.credits_micros + self.adjustments_micros).max(0);
    }

    /// What is still owed.
    pub fn amount_due(&self) -> i64 {
        if self.status == InvoiceStatus::Paid {
            return 0;
        }
        (self.total_micros - self.credited_micros).max(0)
    }

    /// Whether its review window is over.
    pub fn ready_to_finalize(&self, now: DateTime<Utc>) -> bool {
        self.status == InvoiceStatus::Draft && self.review_ends_at <= now
    }

    /// Add a staff adjustment while it is a draft.
    pub fn adjust(
        &mut self,
        line_id: Uuid,
        amount_micros: i64,
        description: &str,
    ) -> Result<InvoiceLine, DomainError> {
        if self.status != InvoiceStatus::Draft {
            return Err(invalid(format!(
                "invoice {} is {}: a finalized invoice is never edited; issue a credit note",
                self.number,
                self.status.as_str()
            )));
        }
        if amount_micros == 0 {
            return Err(invalid("an adjustment must not be zero"));
        }
        whole_cents("amount_micros", amount_micros)?;
        let description = bounded_text("description", description, 1, 200)?;
        let line = InvoiceLine::bare(
            line_id,
            self.id,
            LineKind::Adjustment,
            description,
            amount_micros,
        );
        self.adjustments_micros += amount_micros;
        self.retotal();
        self.lines.push(line.clone());
        Ok(line)
    }

    /// Finalize: due after `terms_days`; nothing to pay means paid now.
    pub fn finalize(&mut self, now: DateTime<Utc>, terms_days: i64) -> Result<(), DomainError> {
        if self.status != InvoiceStatus::Draft {
            return Err(invalid(format!(
                "invoice {} is already {}",
                self.number,
                self.status.as_str()
            )));
        }
        self.finalized_at = Some(now);
        self.due_at = Some(now + Duration::days(terms_days));
        if self.total_micros == 0 {
            self.status = InvoiceStatus::Paid;
            self.paid_at = Some(now);
        } else {
            self.status = InvoiceStatus::Open;
        }
        Ok(())
    }

    /// Paid (through the provider or recorded by staff).
    pub fn mark_paid(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if !self.status.unpaid() {
            return Err(invalid(format!(
                "invoice {} is {}; only an open or past-due invoice can be paid",
                self.number,
                self.status.as_str()
            )));
        }
        self.status = InvoiceStatus::Paid;
        self.paid_at = Some(now);
        Ok(())
    }

    /// Whole days past its due date while unpaid.
    pub fn days_overdue(&self, now: DateTime<Utc>) -> Option<i64> {
        let due = self.due_at.filter(|_| self.status.unpaid())?;
        (now > due).then(|| (now - due).num_days())
    }
}

/// A correction of a finalized invoice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreditNote {
    pub id: Uuid,
    pub invoice_id: Uuid,
    pub account_id: Uuid,
    pub number: String,
    pub amount_micros: i64,
    pub reason: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub provider_ref: Option<String>,
    /// The account credit a note on a paid invoice became.
    pub account_credit_id: Option<Uuid>,
}

/// What a credit note did to its invoice.
#[derive(Clone, Debug, PartialEq)]
pub struct Correction {
    pub note: CreditNote,
    /// The invoice was paid already: the note's amount becomes an account
    /// credit for later invoices.
    pub to_account_credit: bool,
}

impl Invoice {
    /// Issue a credit note: never edits the invoice's lines or total, only
    /// what is credited against it.
    pub fn credit_note(
        &mut self,
        (id, number): (Uuid, String),
        amount_micros: i64,
        reason: &str,
        (by, now): (&str, DateTime<Utc>),
    ) -> Result<Correction, DomainError> {
        if self.status == InvoiceStatus::Draft {
            return Err(invalid(
                "a draft is adjusted, not credited; credit notes correct finalized invoices",
            ));
        }
        let creditable = self.total_micros - self.credited_micros;
        if amount_micros <= 0 || amount_micros > creditable {
            return Err(invalid(format!(
                "a credit note on {} must be between 0.01 and {}",
                self.number,
                format(creditable)
            )));
        }
        whole_cents("amount_micros", amount_micros)?;
        let to_account_credit = self.status == InvoiceStatus::Paid;
        self.credited_micros += amount_micros;
        if !to_account_credit && self.amount_due() == 0 {
            self.status = InvoiceStatus::Paid;
            self.paid_at = Some(now);
        }
        let note = CreditNote {
            id,
            invoice_id: self.id,
            account_id: self.account_id,
            number,
            amount_micros,
            reason: bounded_text("reason", reason, 1, 500)?,
            created_by: by.to_string(),
            created_at: now,
            provider_ref: None,
            account_credit_id: None,
        };
        Ok(Correction {
            note,
            to_account_credit,
        })
    }
}

mod draft;
pub use draft::{Draft, DraftInput, build_draft};

#[cfg(test)]
mod tests;
