//! system.billing.list_prices (business-spec system_catalog,
//! platform_operations.metering rules): the price book versions that rate
//! one account's usage - the books of its plans, in its mode - one row per
//! price entry of every version, so past hours can be re-checked. M1 only:
//! prices, no usage. A version's rows end where the next version of its
//! book and mode starts.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::meters::{Mode, unit_of};
use super::plans::PlanKind;
use super::price_book::PriceVersion;

/// One row of system.billing.list_prices.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ListPrice {
    pub price_id: Uuid,
    pub account_id: Uuid,
    /// The price book's code (books have no other id).
    pub book: String,
    pub version: i32,
    pub plan: PlanKind,
    pub mode: Mode,
    pub meter: String,
    pub unit: String,
    /// The meter keys the price applies to (empty = any).
    pub keys: BTreeMap<String, String>,
    pub currency: String,
    /// Millionths of the currency unit per unit of the meter.
    pub unit_price_micros: i64,
    pub effective_from: DateTime<Utc>,
    /// When the next version of the book and mode starts; None while in force.
    pub effective_until: Option<DateTime<Utc>>,
}

/// A stable id per account and price entry (versions are never edited, so
/// an entry keeps its position).
pub fn price_id(account: Uuid, version: Uuid, entry: usize) -> Uuid {
    let name = format!("noddle-lake:list-price:{account}:{version}:{entry}");
    Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes())
}

/// The list prices of `account` in `mode`, rated with `books`: every
/// version of those books in that mode, by book, version and entry.
pub fn list_prices(
    account: Uuid,
    mode: Mode,
    books: &BTreeSet<String>,
    versions: &[PriceVersion],
) -> Vec<ListPrice> {
    let mut ours: Vec<&PriceVersion> = versions
        .iter()
        .filter(|v| v.mode == mode && books.contains(&v.book))
        .collect();
    ours.sort_by(|a, b| (&a.book, a.effective_from).cmp(&(&b.book, b.effective_from)));
    let mut out = Vec::new();
    for (i, v) in ours.iter().enumerate() {
        let until = ours
            .get(i + 1)
            .filter(|next| next.book == v.book)
            .map(|next| next.effective_from);
        for (n, e) in v.entries.iter().enumerate() {
            out.push(ListPrice {
                price_id: price_id(account, v.id, n),
                account_id: account,
                book: v.book.clone(),
                version: v.version,
                plan: v.plan,
                mode,
                meter: e.meter.clone(),
                unit: unit_of(&e.meter).unwrap_or_default().to_string(),
                keys: e.keys.clone(),
                currency: v.currency.clone(),
                unit_price_micros: e.unit_price_micros,
                effective_from: v.effective_from,
                effective_until: until,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::price_book::PriceEntry;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn version(n: u128, book: &str, mode: Mode, v: i32, from: &str) -> PriceVersion {
        PriceVersion {
            id: Uuid::from_u128(n),
            book: book.into(),
            plan: PlanKind::PayAsYouGo,
            mode,
            version: v,
            effective_from: t(from),
            currency: "usd".into(),
            entries: vec![
                PriceEntry {
                    meter: "compute".into(),
                    keys: BTreeMap::new(),
                    unit_price_micros: 400_000,
                },
                PriceEntry {
                    meter: "egress".into(),
                    keys: [("tier".to_string(), "x".to_string())].into(),
                    unit_price_micros: 90_000,
                },
            ],
            monthly_fees: vec![],
            note: String::new(),
            created_by: "bill".into(),
            created_at: t(from),
        }
    }

    #[test]
    fn every_version_of_the_accounts_books_in_its_mode_with_its_end() {
        let account = Uuid::from_u128(1);
        let versions = vec![
            version(12, "pay_as_you_go", Mode::Saas, 2, "2026-06-01T00:00:00Z"),
            version(11, "pay_as_you_go", Mode::Saas, 1, "2026-01-01T00:00:00Z"),
            version(13, "pay_as_you_go", Mode::Hybrid, 1, "2026-01-01T00:00:00Z"),
            version(14, "committed", Mode::Saas, 1, "2026-01-01T00:00:00Z"),
        ];
        let books: BTreeSet<String> = ["pay_as_you_go".to_string()].into();
        let rows = list_prices(account, Mode::Saas, &books, &versions);
        assert_eq!(rows.len(), 4, "two versions of one book, two entries each");
        assert_eq!(rows[0].version, 1);
        assert_eq!(rows[0].effective_until, Some(t("2026-06-01T00:00:00Z")));
        assert_eq!(rows[2].version, 2);
        assert_eq!(rows[2].effective_until, None);
        assert_eq!(rows[1].unit, "GB");
        assert_eq!(rows[1].keys["tier"], "x");
        assert_eq!(rows[0].price_id, price_id(account, Uuid::from_u128(11), 0));
        assert_ne!(
            rows[0].price_id,
            price_id(Uuid::from_u128(2), Uuid::from_u128(11), 0),
            "another account's row is another row"
        );
        assert!(
            rows.iter()
                .all(|r| r.mode == Mode::Saas && r.account_id == account)
        );
    }
}
