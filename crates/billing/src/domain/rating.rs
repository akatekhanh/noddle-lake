//! Rating: one usage record of the ledger becomes one rated line, priced
//! with the plan and price-book version in force at its hour. The rated
//! line's id is the usage record's, so rating twice changes nothing.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::invalid;
use super::meters::Mode;
use super::money::amount;
use super::plans::{PlanAssignment, PlanKind, plan_at};
use super::price_book::{PriceVersion, version_at};
use lake_kernel::domain::DomainError;

/// One usage record as the ledger holds it (platform.usage_records).
#[derive(Clone, Debug, PartialEq)]
pub struct UsageLine {
    pub record_id: Uuid,
    /// The ledger's sequence: the rating job's cursor.
    pub seq: i64,
    pub usage_hour: DateTime<Utc>,
    pub account_id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub meter: String,
    pub unit: String,
    pub quantity: f64,
    pub product: Option<String>,
    pub keys: Map<String, Value>,
    pub tags: Map<String, Value>,
}

/// How a line was rated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateStatus {
    /// Priced by an entry of the version in force.
    Rated,
    /// No version or no matching entry: amount 0, kept for re-rating.
    Unpriced,
    /// The account's mode does not bill this meter (hybrid and byoc bill
    /// platform NU only): amount 0.
    NotBillable,
}

impl RateStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RateStatus::Rated => "rated",
            RateStatus::Unpriced => "unpriced",
            RateStatus::NotBillable => "not_billable",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "rated" => Ok(RateStatus::Rated),
            "unpriced" => Ok(RateStatus::Unpriced),
            "not_billable" => Ok(RateStatus::NotBillable),
            other => Err(invalid(format!("{other:?} is not a rating status"))),
        }
    }
}

/// One rated usage record.
#[derive(Clone, Debug, PartialEq)]
pub struct RatedLine {
    /// The usage record's id.
    pub usage_record_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub usage_hour: DateTime<Utc>,
    pub meter: String,
    pub unit: String,
    pub product: Option<String>,
    pub quantity: f64,
    pub plan: PlanKind,
    pub book: String,
    pub price_version_id: Option<Uuid>,
    pub unit_price_micros: i64,
    pub amount_micros: i64,
    pub currency: Option<String>,
    pub status: RateStatus,
    pub tags: Map<String, Value>,
    pub rated_at: DateTime<Utc>,
    /// The invoice it was billed on (set when a draft takes it).
    pub invoice_id: Option<Uuid>,
}

/// What rating one account's usage needs.
pub struct AccountRating<'a> {
    pub mode: Mode,
    /// The account's plan history.
    pub plans: &'a [PlanAssignment],
    /// Its plan before any recorded change.
    pub implied: &'a PlanAssignment,
    /// Every price version.
    pub versions: &'a [PriceVersion],
}

/// The rated line of `line`.
pub fn rate(line: &UsageLine, ctx: &AccountRating<'_>, now: DateTime<Utc>) -> RatedLine {
    let plan = plan_at(ctx.plans, ctx.implied, line.usage_hour);
    let version = version_at(ctx.versions, &plan.book, ctx.mode, line.usage_hour);
    let entry = version.and_then(|v| v.price_for(&line.meter, &line.keys));
    let status = match entry {
        _ if !ctx.mode.bills(&line.unit) => RateStatus::NotBillable,
        Some(_) => RateStatus::Rated,
        None => RateStatus::Unpriced,
    };
    let unit_price = match status {
        RateStatus::Rated => entry.map_or(0, |e| e.unit_price_micros),
        _ => 0,
    };
    RatedLine {
        usage_record_id: line.record_id,
        account_id: line.account_id,
        workspace_id: line.workspace_id,
        usage_hour: line.usage_hour,
        meter: line.meter.clone(),
        unit: line.unit.clone(),
        product: line.product.clone(),
        quantity: line.quantity,
        plan: plan.plan,
        book: plan.book.clone(),
        price_version_id: version.map(|v| v.id),
        unit_price_micros: unit_price,
        amount_micros: amount(line.quantity, unit_price),
        currency: version.map(|v| v.currency.clone()),
        status,
        tags: line.tags.clone(),
        rated_at: now,
        invoice_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::price_book::PriceEntry;
    use serde_json::json;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn version(id: u128, start: &str, price: i64) -> PriceVersion {
        PriceVersion {
            id: Uuid::from_u128(id),
            book: "pay_as_you_go".into(),
            plan: PlanKind::PayAsYouGo,
            mode: Mode::Saas,
            version: i32::try_from(id).unwrap(),
            effective_from: t(start),
            currency: "usd".into(),
            entries: vec![PriceEntry {
                meter: "compute".into(),
                keys: Default::default(),
                unit_price_micros: price,
            }],
            monthly_fees: vec![],
            note: String::new(),
            created_by: "seed".into(),
            created_at: t(start),
        }
    }

    fn line(hour: &str, meter: &str, unit: &str) -> UsageLine {
        UsageLine {
            record_id: Uuid::from_u128(9),
            seq: 1,
            usage_hour: t(hour),
            account_id: Uuid::from_u128(7),
            workspace_id: None,
            meter: meter.into(),
            unit: unit.into(),
            quantity: 2.5,
            product: None,
            keys: json!({"engine": "duckdb"}).as_object().unwrap().clone(),
            tags: Map::new(),
        }
    }

    // covers("AC-BILL-02")
    #[test]
    fn usage_is_rated_with_the_version_in_force_at_its_hour() {
        let versions = vec![
            version(1, "2026-01-01T00:00:00Z", 1_000_000),
            version(2, "2026-12-10T00:00:00Z", 3_000_000),
        ];
        let implied = PlanAssignment::implied(Uuid::from_u128(7), false, t("2026-01-01T00:00:00Z"));
        let ctx = AccountRating {
            mode: Mode::Saas,
            plans: &[],
            implied: &implied,
            versions: &versions,
        };
        let now = t("2026-12-12T00:00:00Z");
        let before = rate(&line("2026-12-09T23:00:00Z", "compute", "NU"), &ctx, now);
        let after = rate(&line("2026-12-10T00:00:00Z", "compute", "NU"), &ctx, now);
        assert_eq!(before.amount_micros, 2_500_000);
        assert_eq!(after.amount_micros, 7_500_000);
        assert_eq!(before.price_version_id, Some(Uuid::from_u128(1)));
        let missing = rate(&line("2026-12-10T00:00:00Z", "egress", "GB"), &ctx, now);
        assert_eq!(missing.status, RateStatus::Unpriced);
        assert_eq!(missing.amount_micros, 0);
    }

    #[test]
    fn hybrid_never_bills_storage_or_egress() {
        let mut v = version(1, "2026-01-01T00:00:00Z", 1_000_000);
        v.mode = Mode::Hybrid;
        v.entries.push(PriceEntry {
            meter: "egress".into(),
            keys: Default::default(),
            unit_price_micros: 5,
        });
        let versions = vec![v];
        let implied = PlanAssignment::implied(Uuid::from_u128(7), false, t("2026-01-01T00:00:00Z"));
        let ctx = AccountRating {
            mode: Mode::Hybrid,
            plans: &[],
            implied: &implied,
            versions: &versions,
        };
        let now = t("2026-12-12T00:00:00Z");
        let egress = rate(&line("2026-12-10T00:00:00Z", "egress", "GB"), &ctx, now);
        assert_eq!(egress.status, RateStatus::NotBillable);
        assert_eq!(egress.amount_micros, 0);
        let nu = rate(&line("2026-12-10T00:00:00Z", "compute", "NU"), &ctx, now);
        assert_eq!(nu.status, RateStatus::Rated);
    }
}
