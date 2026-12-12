//! Development price books: obviously fake placeholder numbers (every NU
//! is 1.00 in saas and 0.50 in hybrid and byoc), so the console has
//! something to rate with. Never real prices; production books are created
//! through createPriceVersion.

use std::collections::BTreeMap;

use chrono::{DateTime, TimeZone, Utc};
use uuid::Uuid;

use super::meters::{METERS, Mode};
use super::money::MICROS_PER_UNIT;
use super::plans::PlanKind;
use super::price_book::{MonthlyFee, PriceEntry, PriceVersion};

/// The note every seeded version carries.
pub const PLACEHOLDER_NOTE: &str =
    "Development placeholder prices - not real prices. Replace with a reviewed price book.";

/// When the seeded versions take effect (before any dev usage).
pub fn seed_start() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
        .single()
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// Placeholder unit price of a meter in a mode, for the pay-as-you-go
/// book; committed is 80% of it, trial the same as pay-as-you-go.
fn placeholder_price(unit: &str, mode: Mode) -> i64 {
    match (unit, mode) {
        ("NU", Mode::Saas) => MICROS_PER_UNIT,
        ("NU", _) => MICROS_PER_UNIT / 2,
        ("1M tokens", _) => MICROS_PER_UNIT,
        _ => MICROS_PER_UNIT / 10,
    }
}

fn entries(plan: PlanKind, mode: Mode) -> Vec<PriceEntry> {
    let mut out = Vec::new();
    for (meter, unit) in METERS {
        if !mode.bills(unit) {
            continue;
        }
        let base = placeholder_price(unit, mode);
        let price = if plan == PlanKind::Committed {
            base * 8 / 10
        } else {
            base
        };
        out.push(PriceEntry {
            meter: meter.to_string(),
            keys: BTreeMap::new(),
            unit_price_micros: price,
        });
    }
    out
}

fn fees(mode: Mode) -> Vec<MonthlyFee> {
    if mode != Mode::Byoc {
        return Vec::new();
    }
    vec![MonthlyFee {
        code: "byoc_support".into(),
        description: "BYOC support tier (placeholder)".into(),
        amount_micros: 100 * MICROS_PER_UNIT,
    }]
}

/// Version 1 of the trial, pay-as-you-go and committed books in every
/// mode; ids are stable so seeding twice inserts nothing new.
pub fn dev_price_books() -> Vec<PriceVersion> {
    let start = seed_start();
    let mut out = Vec::new();
    for plan in [PlanKind::Trial, PlanKind::PayAsYouGo, PlanKind::Committed] {
        for mode in Mode::ALL {
            let name = format!(
                "noddle-lake:dev-price-book:{}:{}",
                plan.as_str(),
                mode.as_str()
            );
            out.push(PriceVersion {
                id: Uuid::new_v5(&Uuid::NAMESPACE_URL, name.as_bytes()),
                book: plan.standard_book().to_string(),
                plan,
                mode,
                version: 1,
                effective_from: start,
                currency: "usd".into(),
                entries: entries(plan, mode),
                monthly_fees: fees(mode),
                note: PLACEHOLDER_NOTE.into(),
                created_by: "seed".into(),
                created_at: start,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_books_cover_every_plan_but_enterprise_in_every_mode() {
        let books = dev_price_books();
        assert_eq!(books.len(), 9);
        let hybrid = books
            .iter()
            .find(|b| b.mode == Mode::Hybrid && b.plan == PlanKind::PayAsYouGo)
            .unwrap();
        assert!(
            hybrid
                .entries
                .iter()
                .all(|e| e.unit_price_micros == 500_000)
        );
        assert!(!hybrid.entries.iter().any(|e| e.meter == "egress"));
        assert_eq!(books[0].id, dev_price_books()[0].id);
    }
}
