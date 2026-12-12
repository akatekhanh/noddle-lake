//! Drafting one account's invoice at a cycle close: usage lines per meter,
//! product and workspace, monthly fees, commitment shortfalls, then credits.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{Invoice, InvoiceLine, InvoiceStatus, LineKind, invoice_number};
use crate::domain::credits::{Credit, Draw, draw};
use crate::domain::money::round_to_cent;
use crate::domain::price_book::MonthlyFee;
use crate::domain::rating::{RateStatus, RatedLine};

/// What a cycle close needs to draft one account's invoice.
pub struct DraftInput<'a> {
    pub invoice_id: Uuid,
    pub account_id: Uuid,
    pub period: (DateTime<Utc>, DateTime<Utc>),
    pub currency: &'a str,
    /// Unbilled rated lines of the account before the period's end.
    pub rated: &'a [RatedLine],
    pub fees: &'a [MonthlyFee],
    /// (commitment id, shortfall) of minimum commitments ending in the period.
    pub shortfalls: &'a [(Uuid, i64)],
    pub credits: &'a [Credit],
    pub review_days: i64,
    pub now: DateTime<Utc>,
}

/// A draft and what creating it consumes.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub invoice: Invoice,
    /// The rated lines it bills (marked billed with it).
    pub rated_ids: Vec<Uuid>,
    pub draws: Vec<Draw>,
    pub settled_commitments: Vec<Uuid>,
}

type UsageKey = (String, Option<String>, Option<Uuid>);

/// Usage lines per meter, product and workspace (zero amounts left out:
/// unpriced and, in hybrid and byoc, storage and egress).
fn usage_lines(invoice_id: Uuid, rated: &[RatedLine]) -> Vec<InvoiceLine> {
    let mut groups: BTreeMap<UsageKey, (f64, i64, String)> = BTreeMap::new();
    for r in rated.iter().filter(|r| r.status == RateStatus::Rated) {
        let key = (r.meter.clone(), r.product.clone(), r.workspace_id);
        let g = groups.entry(key).or_insert((0.0, 0, r.unit.clone()));
        g.0 += r.quantity;
        g.1 += r.amount_micros;
    }
    let mut out = Vec::new();
    for ((meter, product, workspace), (quantity, micros, unit)) in groups {
        let amount = round_to_cent(micros);
        if amount == 0 {
            continue;
        }
        let mut line = InvoiceLine::bare(
            Uuid::nil(),
            invoice_id,
            LineKind::Usage,
            format!("{meter} ({unit})"),
            amount,
        );
        line.meter = Some(meter);
        line.product = product;
        line.workspace_id = workspace;
        line.quantity = quantity;
        line.unit = Some(unit);
        out.push(line);
    }
    out
}

fn charge_lines(input: &DraftInput<'_>) -> Vec<InvoiceLine> {
    let mut out = usage_lines(input.invoice_id, input.rated);
    for fee in input.fees {
        let amount = round_to_cent(fee.amount_micros);
        if amount > 0 {
            let desc = format!("{} (monthly)", fee.description);
            out.push(InvoiceLine::bare(
                Uuid::nil(),
                input.invoice_id,
                LineKind::Fee,
                desc,
                amount,
            ));
        }
    }
    for (commitment, shortfall) in input.shortfalls {
        let mut line = InvoiceLine::bare(
            Uuid::nil(),
            input.invoice_id,
            LineKind::CommitmentShortfall,
            "Minimum commitment shortfall".into(),
            round_to_cent(*shortfall),
        );
        line.commitment_id = Some(*commitment);
        out.push(line);
    }
    out
}

/// The draft invoice of one account's closed cycle; None when there is
/// nothing to bill and no usage to mark billed.
pub fn build_draft(input: &DraftInput<'_>) -> Option<Draft> {
    let mut lines = charge_lines(input);
    if lines.is_empty() && input.rated.is_empty() {
        return None;
    }
    let subtotal: i64 = lines.iter().map(|l| l.amount_micros).sum();
    let draws = draw(input.credits, subtotal, input.period);
    for d in &draws {
        let mut line = InvoiceLine::bare(
            Uuid::nil(),
            input.invoice_id,
            LineKind::Credit,
            "Credit applied".into(),
            -d.amount_micros,
        );
        line.credit_id = Some(d.credit_id);
        lines.push(line);
    }
    for (n, line) in lines.iter_mut().enumerate() {
        line.id = Uuid::new_v5(&input.invoice_id, format!("line:{n}").as_bytes());
    }
    let credits: i64 = draws.iter().map(|d| d.amount_micros).sum();
    let mut invoice = Invoice {
        id: input.invoice_id,
        account_id: input.account_id,
        number: invoice_number(input.account_id, input.period.0),
        period_start: input.period.0,
        period_end: input.period.1,
        status: InvoiceStatus::Draft,
        currency: input.currency.to_string(),
        subtotal_micros: subtotal,
        credits_micros: credits,
        adjustments_micros: 0,
        total_micros: 0,
        credited_micros: 0,
        created_at: input.now,
        review_ends_at: input.now + Duration::days(input.review_days),
        finalized_at: None,
        due_at: None,
        paid_at: None,
        provider_invoice_id: None,
        provider_url: None,
        lines,
    };
    invoice.retotal();
    Some(Draft {
        invoice,
        rated_ids: input.rated.iter().map(|r| r.usage_record_id).collect(),
        draws,
        settled_commitments: input.shortfalls.iter().map(|(c, _)| *c).collect(),
    })
}
