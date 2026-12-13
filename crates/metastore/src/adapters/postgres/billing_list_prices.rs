//! The source of system.billing.list_prices (migration 0034): each
//! account's list prices, written by the billing pass. A changed row takes
//! a new seq (the export cursor) and recorded_at, so the export carries it
//! again; an unchanged one is left alone; rows are never deleted.

use async_trait::async_trait;
use serde_json::{Map, Value};

use super::billing_store::PgBillingStore;
use super::db_err;
use lake_billing::domain::list_prices::ListPrice;
use lake_billing::ports::ListPriceStore;
use lake_kernel::application::AppResult;

const UPSERT: &str = "INSERT INTO platform.billing_list_prices AS l (price_id, account_id, book, \
     version, plan, mode, meter, unit, keys, currency, unit_price_micros, effective_from, \
     effective_until) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
     ON CONFLICT (price_id) DO UPDATE SET book = excluded.book, version = excluded.version, \
     plan = excluded.plan, mode = excluded.mode, meter = excluded.meter, unit = excluded.unit, \
     keys = excluded.keys, currency = excluded.currency, \
     unit_price_micros = excluded.unit_price_micros, effective_from = excluded.effective_from, \
     effective_until = excluded.effective_until, \
     seq = nextval('platform.billing_list_prices_seq_seq'), recorded_at = now() \
     WHERE (l.book, l.version, l.plan, l.mode, l.meter, l.unit, l.keys, l.currency, \
     l.unit_price_micros, l.effective_from, l.effective_until) IS DISTINCT FROM \
     (excluded.book, excluded.version, excluded.plan, excluded.mode, excluded.meter, \
     excluded.unit, excluded.keys, excluded.currency, excluded.unit_price_micros, \
     excluded.effective_from, excluded.effective_until)";

/// The meter keys as stored (a JSON object of strings).
fn keys_json(p: &ListPrice) -> Value {
    let keys: Map<String, Value> = p
        .keys
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    Value::Object(keys)
}

#[async_trait]
impl ListPriceStore for PgBillingStore {
    async fn save_list_prices(&self, rows: &[ListPrice]) -> AppResult<u64> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let mut written = 0;
        for p in rows {
            let done = sqlx::query(UPSERT)
                .bind(p.price_id)
                .bind(p.account_id)
                .bind(&p.book)
                .bind(p.version)
                .bind(p.plan.as_str())
                .bind(p.mode.as_str())
                .bind(&p.meter)
                .bind(&p.unit)
                .bind(keys_json(p))
                .bind(&p.currency)
                .bind(p.unit_price_micros)
                .bind(p.effective_from)
                .bind(p.effective_until)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            written += done.rows_affected();
        }
        tx.commit().await.map_err(db_err)?;
        Ok(written)
    }
}
