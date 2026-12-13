//! system.billing.list_prices rows (agent.proto SystemExport.rows_json):
//! one object per list price keyed by every column, the unit price in
//! millionths of the currency unit, the meter keys as JSON text.

use serde_json::{Map, Value, json};

use super::{json_text, ts};
use lake_billing::domain::list_prices::ListPrice;

pub(super) fn price_row(p: &ListPrice) -> Map<String, Value> {
    let keys: Map<String, Value> = p
        .keys
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    let pairs = [
        ("price_id", json!(p.price_id.to_string())),
        ("account_id", json!(p.account_id.to_string())),
        ("price_book_id", json!(p.book)),
        ("price_book_version", json!(p.version)),
        ("plan", json!(p.plan.as_str())),
        ("deployment_mode", json!(p.mode.as_str())),
        ("meter", json!(p.meter)),
        ("unit", json!(p.unit)),
        ("usage_keys", json_text(&keys)),
        ("currency", json!(p.currency)),
        ("unit_price_micros", json!(p.unit_price_micros)),
        ("effective_from", ts(p.effective_from)),
        ("effective_until", p.effective_until.map_or(Value::Null, ts)),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use serde_json::{Value, json};
    use uuid::Uuid;

    use super::super::SourceRows;
    use crate::domain::system_tables::{BILLING_LIST_PRICES, JOB_RUNS};
    use lake_billing::domain::list_prices::ListPrice;

    fn at(secs: i64) -> chrono::DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_765_000_000 + secs, 0).unwrap()
    }

    #[test]
    fn list_prices_carry_every_column_in_micros() {
        use lake_billing::domain::meters::Mode;
        use lake_billing::domain::plans::PlanKind;
        let price = ListPrice {
            price_id: Uuid::from_u128(1),
            account_id: Uuid::from_u128(2),
            book: "pay_as_you_go".into(),
            version: 3,
            plan: PlanKind::PayAsYouGo,
            mode: Mode::Hybrid,
            meter: "compute".into(),
            unit: "NU".into(),
            keys: [("size".to_string(), "small".to_string())].into(),
            currency: "usd".into(),
            unit_price_micros: 450_000,
            effective_from: at(0),
            effective_until: None,
        };
        let rows = SourceRows::BillingListPrices(vec![price])
            .rows(&BILLING_LIST_PRICES)
            .unwrap();
        let row = rows[0].as_object().unwrap();
        assert_eq!(row.len(), BILLING_LIST_PRICES.columns.len());
        assert!(
            BILLING_LIST_PRICES
                .columns
                .iter()
                .all(|(c, _)| row.contains_key(*c))
        );
        assert_eq!(row["unit_price_micros"], json!(450_000));
        assert_eq!(row["price_book_version"], json!(3));
        assert_eq!(row["deployment_mode"], "hybrid");
        assert_eq!(row["effective_until"], Value::Null);
        let keys = row["usage_keys"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(keys).unwrap(),
            json!({"size": "small"})
        );
        assert!(
            SourceRows::BillingListPrices(vec![])
                .rows(&JOB_RUNS)
                .is_err()
        );
    }
}
