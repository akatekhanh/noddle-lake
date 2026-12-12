//! Billing response shapes. Times are epoch milliseconds; money is integer
//! micros with the currency beside it. A customer's reference at the
//! payment provider is never shown, only whether there is one.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use lake_billing::application::budgets::BudgetStatus;
use lake_billing::application::dunning::DunningEntry;
use lake_billing::application::views::{AccountBilling, AccountLine};
use lake_billing::domain::alerts::Alert;
use lake_billing::domain::credits::{Commitment, Credit};
use lake_billing::domain::invoices::{CreditNote, Invoice, InvoiceLine};
use lake_billing::domain::plans::PlanAssignment;
use lake_billing::domain::price_book::PriceVersion;
use lake_billing::domain::profile::BillingProfile;
use lake_billing::ports::{BillableAccount, RatedFilter, RatedRow};

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

fn opt_ms(t: Option<DateTime<Utc>>) -> Option<i64> {
    t.map(ms)
}

pub fn price_version(v: &PriceVersion) -> Value {
    let entries: Vec<Value> = v
        .entries
        .iter()
        .map(
            |e| json!({"meter": e.meter, "keys": e.keys, "unit_price_micros": e.unit_price_micros}),
        )
        .collect();
    let fees: Vec<Value> = v
        .monthly_fees
        .iter()
        .map(|f| json!({"code": f.code, "description": f.description, "amount_micros": f.amount_micros}))
        .collect();
    json!({
        "id": v.id, "book": v.book, "plan": v.plan.as_str(), "mode": v.mode.as_str(),
        "version": v.version, "effective_from": ms(v.effective_from), "currency": v.currency,
        "entries": entries, "monthly_fees": fees, "note": v.note,
        "created_by": v.created_by, "created_at": ms(v.created_at),
    })
}

pub fn plan(p: &PlanAssignment) -> Value {
    json!({
        "plan": p.plan.as_str(), "book": p.book, "effective_from": ms(p.effective_from),
        "set_by": p.set_by, "set_at": ms(p.set_at),
    })
}

fn account(a: &BillableAccount) -> Value {
    json!({
        "id": a.id, "name": a.name, "mode": a.mode.as_str(), "status": a.state.as_str(),
        "created_at": ms(a.created_at),
    })
}

pub fn profile(p: &BillingProfile) -> Value {
    json!({
        "provider": p.provider, "has_customer": p.customer_ref.is_some(),
        "payment_method": p.payment_method, "payment_method_at": opt_ms(p.payment_method_at),
        "dunning_hold_until": opt_ms(p.dunning_hold_until),
        "dunning_hold_reason": p.dunning_hold_reason,
        "suspended_for": p.suspended_for.map(|s| s.as_str()), "updated_at": ms(p.updated_at),
    })
}

fn alert(a: &Alert) -> Value {
    json!({
        "id": a.id, "kind": a.kind.as_str(), "severity": a.severity.as_str(),
        "message": a.message, "created_at": ms(a.created_at),
    })
}

pub fn account_billing(b: &AccountBilling) -> Value {
    let history: Vec<Value> = b.plan_history.iter().map(plan).collect();
    let alerts: Vec<Value> = b.alerts.iter().map(alert).collect();
    json!({
        "account": account(&b.account), "plan": plan(&b.plan), "plan_history": history,
        "cycle_start": ms(b.cycle.0), "cycle_end": ms(b.cycle.1), "currency": b.currency,
        "month_to_date_micros": b.month_to_date_micros,
        "credits_remaining_micros": b.credits_remaining_micros,
        "balance_due_micros": b.balance_due_micros, "oldest_overdue_days": b.oldest_overdue_days,
        "profile": profile(&b.profile), "trial_ends_at": opt_ms(b.trial_ends_at),
        "alerts": alerts, "provider": b.provider,
    })
}

pub fn account_line(l: &AccountLine) -> Value {
    let profile = l.profile.as_ref();
    json!({
        "account": account(&l.account), "plan": plan(&l.plan),
        "month_to_date_micros": l.month_to_date_micros,
        "credits_remaining_micros": l.credits_remaining_micros,
        "balance_due_micros": l.balance_due_micros, "oldest_overdue_days": l.oldest_overdue_days,
        "payment_method": profile.and_then(|p| p.payment_method.clone()),
        "suspended_for": profile.and_then(|p| p.suspended_for).map(|s| s.as_str()),
    })
}

pub fn credit(c: &Credit) -> Value {
    json!({
        "id": c.id, "account_id": c.account_id, "kind": c.kind.as_str(),
        "amount_micros": c.amount_micros, "remaining_micros": c.remaining_micros,
        "starts_at": ms(c.starts_at), "expires_at": ms(c.expires_at), "reason": c.reason,
        "granted_by": c.granted_by, "granted_at": ms(c.granted_at),
        "commitment_id": c.commitment_id,
    })
}

pub fn commitment(c: &Commitment) -> Value {
    json!({
        "id": c.id, "account_id": c.account_id, "kind": c.kind.as_str(),
        "amount_micros": c.amount_micros, "starts_at": ms(c.starts_at), "ends_at": ms(c.ends_at),
        "created_by": c.created_by, "created_at": ms(c.created_at),
        "settled_invoice_id": c.settled_invoice_id,
    })
}

fn line(l: &InvoiceLine) -> Value {
    json!({
        "id": l.id, "kind": l.kind.as_str(), "meter": l.meter, "product": l.product,
        "workspace_id": l.workspace_id, "description": l.description, "quantity": l.quantity,
        "unit": l.unit, "amount_micros": l.amount_micros,
    })
}

pub fn invoice(i: &Invoice) -> Value {
    json!({
        "id": i.id, "account_id": i.account_id, "number": i.number,
        "period_start": ms(i.period_start), "period_end": ms(i.period_end),
        "status": i.status.as_str(), "currency": i.currency,
        "subtotal_micros": i.subtotal_micros, "credits_micros": i.credits_micros,
        "adjustments_micros": i.adjustments_micros, "total_micros": i.total_micros,
        "credited_micros": i.credited_micros, "amount_due_micros": i.amount_due(),
        "created_at": ms(i.created_at), "review_ends_at": ms(i.review_ends_at),
        "finalized_at": opt_ms(i.finalized_at), "due_at": opt_ms(i.due_at),
        "paid_at": opt_ms(i.paid_at), "provider_url": i.provider_url,
    })
}

pub fn credit_note(n: &CreditNote) -> Value {
    json!({
        "id": n.id, "invoice_id": n.invoice_id, "number": n.number,
        "amount_micros": n.amount_micros, "reason": n.reason, "created_by": n.created_by,
        "created_at": ms(n.created_at), "account_credit_id": n.account_credit_id,
    })
}

/// An invoice with its lines and credit notes.
pub fn invoice_detail(i: &Invoice, notes: &[CreditNote]) -> Value {
    let mut v = invoice(i);
    v["lines"] = Value::Array(i.lines.iter().map(line).collect());
    v["credit_notes"] = Value::Array(notes.iter().map(credit_note).collect());
    v
}

pub fn dunning_entry(e: &DunningEntry) -> Value {
    json!({
        "invoice": invoice(&e.invoice), "days_overdue": e.days_overdue,
        "hold_until": opt_ms(e.hold_until), "suspended_for": e.suspended_for.map(|s| s.as_str()),
    })
}

pub fn budget(b: &BudgetStatus) -> Value {
    let x = &b.budget;
    json!({
        "id": x.id, "name": x.name, "scope_kind": x.scope.kind(), "scope_value": x.scope.value(),
        "amount_micros": x.amount_micros, "thresholds": x.thresholds, "hard_cap": x.hard_cap,
        "spent_micros": b.spent_micros, "capped": b.capped, "created_by": x.created_by,
        "updated_at": ms(x.updated_at),
    })
}

pub fn rated((filter, rows): &(RatedFilter, Vec<RatedRow>)) -> Value {
    let total: i64 = rows.iter().map(|r| r.amount_micros).sum();
    let rows: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "day": opt_ms(r.day), "account_id": r.account_id,
                "workspace_id": r.workspace_id, "meter": r.meter, "unit": r.unit,
                "product": r.product, "plan": r.plan, "quantity": r.quantity,
                "amount_micros": r.amount_micros, "lines": r.lines,
            })
        })
        .collect();
    json!({
        "start_time": ms(filter.start), "end_time": ms(filter.end), "rows": rows,
        "total_micros": total,
    })
}
