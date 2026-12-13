//! The in-memory list-price source: a changed row takes the next cursor.

use async_trait::async_trait;

use super::MemBillingStore;
use crate::domain::list_prices::ListPrice;
use crate::ports::ListPriceStore;
use lake_kernel::application::AppResult;

impl MemBillingStore {
    /// Every list-price row with its export cursor, by cursor.
    pub fn all_list_prices(&self) -> Vec<(i64, ListPrice)> {
        let mut out: Vec<(i64, ListPrice)> = self.lock().list_prices.values().cloned().collect();
        out.sort_by_key(|(seq, _)| *seq);
        out
    }
}

#[async_trait]
impl ListPriceStore for MemBillingStore {
    async fn save_list_prices(&self, rows: &[ListPrice]) -> AppResult<u64> {
        let mut s = self.lock();
        let mut written = 0;
        for row in rows {
            if s.list_prices
                .get(&row.price_id)
                .is_some_and(|(_, r)| r == row)
            {
                continue;
            }
            s.list_seq += 1;
            let seq = s.list_seq;
            s.list_prices.insert(row.price_id, (seq, row.clone()));
            written += 1;
        }
        Ok(written)
    }
}
