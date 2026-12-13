//! The source rows of a system.billing.list_prices export (ADR-034): the
//! list prices of the export job's own account in its cursor range, read
//! from platform.billing_list_prices as lake_platform. The caller takes the
//! account from the job's row (as lake_scheduler), never from its payload.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::billing_store::corrupt;
use super::db_err;
use crate::domain::{ExportRange, SourceRows};
use lake_billing::domain::list_prices::ListPrice;
use lake_billing::domain::meters::Mode;
use lake_billing::domain::plans::PlanKind;
use lake_kernel::application::AppResult;

#[derive(sqlx::FromRow)]
struct Row {
    price_id: Uuid,
    account_id: Uuid,
    book: String,
    version: i32,
    plan: String,
    mode: String,
    meter: String,
    unit: String,
    keys: Value,
    currency: String,
    unit_price_micros: i64,
    effective_from: DateTime<Utc>,
    effective_until: Option<DateTime<Utc>>,
}

impl Row {
    fn into_domain(self) -> AppResult<ListPrice> {
        let keys: BTreeMap<String, String> = self
            .keys
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(ListPrice {
            price_id: self.price_id,
            account_id: self.account_id,
            book: self.book,
            version: self.version,
            plan: PlanKind::parse(&self.plan).map_err(|e| corrupt("list price plan", e))?,
            mode: Mode::parse(&self.mode).map_err(|e| corrupt("list price mode", e))?,
            meter: self.meter,
            unit: self.unit,
            keys,
            currency: self.currency,
            unit_price_micros: self.unit_price_micros,
            effective_from: self.effective_from,
            effective_until: self.effective_until,
        })
    }
}

pub(super) async fn price_rows(
    pool: &PgPool,
    account: Uuid,
    r: &ExportRange,
    n: usize,
) -> AppResult<SourceRows> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT price_id, account_id, book, version, plan, mode, meter, unit, keys, currency, \
         unit_price_micros, effective_from, effective_until FROM platform.billing_list_prices \
         WHERE account_id = $1 AND seq > $2 AND seq <= $3 ORDER BY seq LIMIT $4",
    )
    .bind(account)
    .bind(r.from)
    .bind(r.to)
    .bind(i64::try_from(n).unwrap_or(i64::MAX))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let prices = rows
        .into_iter()
        .map(Row::into_domain)
        .collect::<AppResult<Vec<_>>>()?;
    Ok(SourceRows::BillingListPrices(prices))
}
