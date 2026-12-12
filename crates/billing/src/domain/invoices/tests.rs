use super::*;
use crate::domain::credits::{Credit, CreditKind};
use crate::domain::plans::PlanKind;
use crate::domain::price_book::MonthlyFee;
use crate::domain::rating::{RateStatus, RatedLine};
use serde_json::Map;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn rated(id: u128, meter: &str, workspace: u128, amount: i64) -> RatedLine {
    RatedLine {
        usage_record_id: Uuid::from_u128(id),
        account_id: Uuid::from_u128(1),
        workspace_id: Some(Uuid::from_u128(workspace)),
        usage_hour: t("2026-11-15T10:00:00Z"),
        meter: meter.into(),
        unit: "NU".into(),
        product: Some("lakehouse".into()),
        quantity: 1.0,
        plan: PlanKind::PayAsYouGo,
        book: "pay_as_you_go".into(),
        price_version_id: Some(Uuid::from_u128(77)),
        unit_price_micros: amount,
        amount_micros: amount,
        currency: Some("usd".into()),
        status: RateStatus::Rated,
        tags: Map::new(),
        rated_at: t("2026-11-15T11:00:00Z"),
        invoice_id: None,
    }
}

fn credit(remaining: i64) -> Credit {
    Credit {
        id: Uuid::from_u128(500),
        account_id: Uuid::from_u128(1),
        kind: CreditKind::Promotion,
        amount_micros: remaining,
        remaining_micros: remaining,
        starts_at: t("2026-01-01T00:00:00Z"),
        expires_at: t("2027-01-01T00:00:00Z"),
        reason: "welcome".into(),
        granted_by: "bill".into(),
        granted_at: t("2026-01-01T00:00:00Z"),
        commitment_id: None,
    }
}

fn input<'a>(
    rated: &'a [RatedLine],
    credits: &'a [Credit],
    fees: &'a [MonthlyFee],
) -> DraftInput<'a> {
    DraftInput {
        invoice_id: Uuid::from_u128(900),
        account_id: Uuid::from_u128(1),
        period: (t("2026-11-01T00:00:00Z"), t("2026-12-01T00:00:00Z")),
        currency: "usd",
        rated,
        fees,
        shortfalls: &[],
        credits,
        review_days: 3,
        now: t("2026-12-01T06:00:00Z"),
    }
}

#[test]
fn cycles_are_utc_months_closed_after_the_lag() {
    let (s, e) = cycle_of(t("2026-12-31T23:59:59Z"));
    assert_eq!(
        (s, e),
        (t("2026-12-01T00:00:00Z"), t("2027-01-01T00:00:00Z"))
    );
    let lag = Duration::hours(3);
    assert_eq!(
        closed_cycle(t("2027-01-01T02:59:00Z"), lag).0,
        t("2026-11-01T00:00:00Z")
    );
    assert_eq!(
        closed_cycle(t("2027-01-01T03:00:00Z"), lag).0,
        t("2026-12-01T00:00:00Z")
    );
}

// covers("AC-BILL-02")
#[test]
fn a_draft_groups_usage_per_meter_product_and_workspace_minus_credits() {
    let lines = vec![
        rated(1, "compute", 10, 1_004_000),
        rated(2, "compute", 10, 2_000_000),
        rated(3, "compute", 11, 500_000),
        rated(4, "sql_warehouse", 10, 0),
    ];
    let credits = vec![credit(1_000_000)];
    let fees = vec![MonthlyFee {
        code: "support".into(),
        description: "Support tier".into(),
        amount_micros: 2_000_000,
    }];
    let draft = build_draft(&input(&lines, &credits, &fees)).unwrap();
    let inv = &draft.invoice;
    let usage: Vec<_> = inv
        .lines
        .iter()
        .filter(|l| l.kind == LineKind::Usage)
        .collect();
    assert_eq!(usage.len(), 2, "zero-amount groups are left out");
    assert_eq!(usage[0].amount_micros, 3_000_000, "rounded to cents");
    assert_eq!(inv.subtotal_micros, 3_000_000 + 500_000 + 2_000_000);
    assert_eq!(inv.credits_micros, 1_000_000);
    assert_eq!(inv.total_micros, 4_500_000);
    assert_eq!(
        draft.rated_ids.len(),
        4,
        "every rated line is marked billed"
    );
    assert_eq!(
        inv.number,
        invoice_number(Uuid::from_u128(1), inv.period_start)
    );
    assert_eq!(inv.review_ends_at, t("2026-12-04T06:00:00Z"));
}

#[test]
fn nothing_to_bill_makes_no_draft() {
    assert!(build_draft(&input(&[], &[], &[])).is_none());
}

#[test]
fn a_finalized_invoice_is_corrected_only_by_credit_notes() {
    let lines = vec![rated(1, "compute", 10, 10_000_000)];
    let mut inv = build_draft(&input(&lines, &[], &[])).unwrap().invoice;
    let now = t("2026-12-04T07:00:00Z");
    inv.adjust(Uuid::from_u128(2), -1_000_000, "goodwill")
        .unwrap();
    assert_eq!(inv.total_micros, 9_000_000);
    assert!(inv.ready_to_finalize(now));
    inv.finalize(now, 14).unwrap();
    assert_eq!(inv.status, InvoiceStatus::Open);
    assert!(inv.adjust(Uuid::from_u128(3), 5, "late").is_err());
    let c = inv
        .credit_note(
            (Uuid::from_u128(4), "CN1".into()),
            4_000_000,
            "outage",
            ("bill", now),
        )
        .unwrap();
    assert!(!c.to_account_credit);
    assert_eq!(inv.amount_due(), 5_000_000);
    assert_eq!(inv.total_micros, 9_000_000, "the total never changes");
    assert!(
        inv.credit_note(
            (Uuid::from_u128(5), "CN2".into()),
            6_000_000,
            "too much",
            ("bill", now)
        )
        .is_err()
    );
    inv.credit_note(
        (Uuid::from_u128(6), "CN3".into()),
        5_000_000,
        "rest",
        ("bill", now),
    )
    .unwrap();
    assert_eq!(inv.status, InvoiceStatus::Paid);
}

#[test]
fn zero_total_invoices_are_paid_at_finalization_and_overdue_counts_days() {
    let lines = vec![rated(1, "compute", 10, 1_000_000)];
    let credits = vec![credit(5_000_000)];
    let mut inv = build_draft(&input(&lines, &credits, &[])).unwrap().invoice;
    inv.finalize(t("2026-12-04T07:00:00Z"), 14).unwrap();
    assert_eq!(inv.status, InvoiceStatus::Paid);
    let lines = vec![rated(1, "compute", 10, 1_000_000)];
    let mut inv = build_draft(&input(&lines, &[], &[])).unwrap().invoice;
    inv.finalize(t("2026-12-04T07:00:00Z"), 14).unwrap();
    assert_eq!(inv.days_overdue(t("2026-12-18T07:00:00Z")), None);
    assert_eq!(inv.days_overdue(t("2027-01-17T08:00:00Z")), Some(30));
}
