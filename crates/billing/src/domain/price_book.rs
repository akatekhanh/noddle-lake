//! Versioned price books (platform_operations.pricing.rules): a book maps
//! (plan, mode, meter, keys) to a unit price; each version has an effective
//! date, and usage is rated with the version in force at its hour. A new
//! version may only start at a future hour, so changing a price never
//! re-prices the past (AC-BILL-02).

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, DurationRound, Utc};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::meters::{Mode, unit_of};
use super::money::{checked_price, currency};
use super::plans::{PlanKind, book_code, next_hour};
use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

/// Most prices one version holds.
pub const MAX_ENTRIES: usize = 500;
/// Most monthly fees one version holds.
pub const MAX_FEES: usize = 20;

/// One unit price: a meter, the meter keys it applies to (a subset of a
/// usage record's keys; empty = any), and the price per unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceEntry {
    pub meter: String,
    pub keys: BTreeMap<String, String>,
    pub unit_price_micros: i64,
}

impl PriceEntry {
    /// Whether every key of this entry has the same value in `keys`.
    fn matches(&self, keys: &Map<String, Value>) -> bool {
        self.keys
            .iter()
            .all(|(k, v)| keys.get(k).is_some_and(|actual| key_text(actual) == *v))
    }
}

/// A usage key's value as a price entry compares it.
pub fn key_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A fixed monthly charge (a byoc support tier, a platform fee).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyFee {
    pub code: String,
    pub description: String,
    pub amount_micros: i64,
}

/// One version of a price book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceVersion {
    pub id: Uuid,
    pub book: String,
    pub plan: PlanKind,
    pub mode: Mode,
    /// 1, 2, ... per (book, mode).
    pub version: i32,
    pub effective_from: DateTime<Utc>,
    pub currency: String,
    pub entries: Vec<PriceEntry>,
    pub monthly_fees: Vec<MonthlyFee>,
    pub note: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
}

impl PriceVersion {
    /// The most specific entry for `meter` whose keys all match `keys`;
    /// ties go to the entry first in key order, so rating is deterministic.
    pub fn price_for(&self, meter: &str, keys: &Map<String, Value>) -> Option<&PriceEntry> {
        self.entries
            .iter()
            .filter(|e| e.meter == meter && e.matches(keys))
            .max_by(|a, b| {
                a.keys
                    .len()
                    .cmp(&b.keys.len())
                    .then_with(|| b.keys.cmp(&a.keys))
            })
    }
}

/// The version of (book, mode) in force at `at`.
pub fn version_at<'a>(
    versions: &'a [PriceVersion],
    book: &str,
    mode: Mode,
    at: DateTime<Utc>,
) -> Option<&'a PriceVersion> {
    versions
        .iter()
        .filter(|v| v.book == book && v.mode == mode && v.effective_from <= at)
        .max_by_key(|v| v.effective_from)
}

/// A requested new version.
#[derive(Clone, Debug, Default)]
pub struct NewPriceVersion {
    pub book: String,
    pub plan: String,
    pub mode: String,
    pub effective_from: Option<DateTime<Utc>>,
    pub currency: String,
    pub entries: Vec<PriceEntry>,
    pub monthly_fees: Vec<MonthlyFee>,
    pub note: String,
}

/// Who creates a version, and when.
pub struct Author<'a> {
    pub id: Uuid,
    pub by: &'a str,
    pub now: DateTime<Utc>,
}

fn check_entries(entries: &[PriceEntry]) -> Result<Vec<PriceEntry>, DomainError> {
    if entries.is_empty() || entries.len() > MAX_ENTRIES {
        return Err(invalid(format!(
            "a price book version has 1 to {MAX_ENTRIES} prices"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        unit_of(&e.meter)?;
        checked_price("unit_price_micros", e.unit_price_micros)?;
        if e.keys.keys().any(|k| k.is_empty() || k.len() > 64) {
            return Err(invalid("price keys are 1 to 64 characters"));
        }
        if !seen.insert((e.meter.clone(), e.keys.clone())) {
            return Err(invalid(format!(
                "two prices for meter {} with the same keys",
                e.meter
            )));
        }
        out.push(e.clone());
    }
    out.sort_by(|a, b| (&a.meter, &a.keys).cmp(&(&b.meter, &b.keys)));
    Ok(out)
}

fn check_fees(fees: &[MonthlyFee]) -> Result<Vec<MonthlyFee>, DomainError> {
    if fees.len() > MAX_FEES {
        return Err(invalid(format!("at most {MAX_FEES} monthly fees")));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(fees.len());
    for f in fees {
        let code = book_code(&f.code)?;
        if !seen.insert(code.clone()) {
            return Err(invalid(format!("monthly fee {code} appears twice")));
        }
        out.push(MonthlyFee {
            code,
            description: bounded_text("fee description", &f.description, 1, 200)?,
            amount_micros: checked_price("fee amount", f.amount_micros)?,
        });
    }
    Ok(out)
}

/// When a new version starts: on an hour boundary, no earlier than the
/// next hour and after every earlier version of the book.
fn check_start(
    requested: Option<DateTime<Utc>>,
    earlier: &[&PriceVersion],
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, DomainError> {
    let start = requested.unwrap_or_else(|| next_hour(now));
    if start.duration_trunc(Duration::hours(1)).ok() != Some(start) {
        return Err(invalid("effective_from must be on the hour (UTC)"));
    }
    if start < next_hour(now) {
        return Err(invalid(
            "effective_from must be the next hour or later: a price change never re-prices the past",
        ));
    }
    if earlier.iter().any(|v| v.effective_from >= start) {
        return Err(invalid(
            "effective_from must be after the book's latest version",
        ));
    }
    Ok(start)
}

/// A new version of a book, checked against the book's existing versions
/// (all modes): the plan and currency of a book never change.
pub fn new_version(
    request: &NewPriceVersion,
    existing: &[PriceVersion],
    author: &Author<'_>,
) -> Result<PriceVersion, DomainError> {
    let book = book_code(&request.book)?;
    let plan = PlanKind::parse(&request.plan)?;
    let mode = Mode::parse(&request.mode)?;
    let currency = currency(&request.currency)?;
    let same_book: Vec<&PriceVersion> = existing.iter().filter(|v| v.book == book).collect();
    if let Some(v) = same_book.iter().find(|v| v.plan != plan) {
        return Err(invalid(format!(
            "price book {book} belongs to the {} plan",
            v.plan.as_str()
        )));
    }
    if let Some(v) = same_book.iter().find(|v| v.currency != currency) {
        return Err(invalid(format!("price book {book} is in {}", v.currency)));
    }
    let earlier: Vec<&PriceVersion> = same_book.into_iter().filter(|v| v.mode == mode).collect();
    let effective_from = check_start(request.effective_from, &earlier, author.now)?;
    let version = earlier.iter().map(|v| v.version).max().unwrap_or(0) + 1;
    Ok(PriceVersion {
        id: author.id,
        book,
        plan,
        mode,
        version,
        effective_from,
        currency,
        entries: check_entries(&request.entries)?,
        monthly_fees: check_fees(&request.monthly_fees)?,
        note: bounded_text("note", &request.note, 0, 500)?,
        created_by: author.by.to_string(),
        created_at: author.now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn entry(meter: &str, keys: &[(&str, &str)], price: i64) -> PriceEntry {
        PriceEntry {
            meter: meter.into(),
            keys: keys
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            unit_price_micros: price,
        }
    }

    fn request(start: Option<DateTime<Utc>>) -> NewPriceVersion {
        NewPriceVersion {
            book: "pay_as_you_go".into(),
            plan: "pay_as_you_go".into(),
            mode: "saas".into(),
            effective_from: start,
            currency: "usd".into(),
            entries: vec![
                entry("compute", &[], 1_000_000),
                entry("compute", &[("engine", "spark")], 2_000_000),
            ],
            monthly_fees: vec![],
            note: String::new(),
        }
    }

    #[test]
    fn the_most_specific_matching_price_wins() {
        let now = t("2026-12-12T10:30:00Z");
        let author = Author {
            id: Uuid::from_u128(1),
            by: "bill",
            now,
        };
        let v = new_version(&request(None), &[], &author).unwrap();
        assert_eq!(v.effective_from, t("2026-12-12T11:00:00Z"));
        assert_eq!(v.version, 1);
        let spark = json!({"engine": "spark", "size": "Small"});
        let duck = json!({"engine": "duckdb"});
        let price = |k: &Value| {
            v.price_for("compute", k.as_object().unwrap())
                .map(|e| e.unit_price_micros)
        };
        assert_eq!(price(&spark), Some(2_000_000));
        assert_eq!(price(&duck), Some(1_000_000));
        assert!(v.price_for("egress", &Map::new()).is_none());
    }

    #[test]
    fn a_new_version_never_starts_in_the_past() {
        let now = t("2026-12-12T10:30:00Z");
        let author = Author {
            id: Uuid::from_u128(1),
            by: "bill",
            now,
        };
        assert!(new_version(&request(Some(t("2026-12-12T10:00:00Z"))), &[], &author).is_err());
        assert!(new_version(&request(Some(t("2026-12-12T11:30:00Z"))), &[], &author).is_err());
        let v1 = new_version(&request(Some(t("2026-12-13T00:00:00Z"))), &[], &author).unwrap();
        let existing = vec![v1];
        assert!(
            new_version(
                &request(Some(t("2026-12-12T12:00:00Z"))),
                &existing,
                &author
            )
            .is_err(),
            "must follow the latest version"
        );
        let v2 = new_version(
            &request(Some(t("2026-12-14T00:00:00Z"))),
            &existing,
            &author,
        )
        .unwrap();
        assert_eq!(v2.version, 2);
        let mut other_plan = request(Some(t("2026-12-15T00:00:00Z")));
        other_plan.plan = "committed".into();
        assert!(new_version(&other_plan, &existing, &author).is_err());
        let versions = vec![existing[0].clone(), v2];
        let at = |s| version_at(&versions, "pay_as_you_go", Mode::Saas, t(s)).map(|v| v.version);
        assert_eq!(at("2026-12-12T23:00:00Z"), None);
        assert_eq!(at("2026-12-13T05:00:00Z"), Some(1));
        assert_eq!(at("2026-12-14T00:00:00Z"), Some(2));
    }

    #[test]
    fn duplicate_prices_are_refused() {
        let author = Author {
            id: Uuid::from_u128(1),
            by: "bill",
            now: t("2026-12-12T10:30:00Z"),
        };
        let mut r = request(None);
        r.entries.push(entry("compute", &[], 5));
        assert!(new_version(&r, &[], &author).is_err());
        r.entries = vec![entry("cpu", &[], 5)];
        assert!(new_version(&r, &[], &author).is_err());
    }
}
