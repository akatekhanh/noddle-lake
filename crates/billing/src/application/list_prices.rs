//! The source of system.billing.list_prices: each account's list prices
//! (domain::list_prices), refreshed by the billing pass. A row changes when
//! a new version of its book starts (its effective_until) and new rows come
//! with a new version or plan; the store gives a changed row a new export
//! cursor, so the system-table export carries it again.
//!
//! Each process remembers a fingerprint of what it last wrote per account,
//! so an unchanged account costs no write; a restart writes each account
//! once more, which changes nothing.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

use uuid::Uuid;

use super::Ctx;
use super::prices::implied_plan;
use crate::domain::list_prices::{ListPrice, list_prices};
use crate::ports::AccountState;
use lake_kernel::application::AppResult;

fn fingerprint(rows: &[ListPrice]) -> u64 {
    let mut h = DefaultHasher::new();
    rows.hash(&mut h);
    h.finish()
}

#[derive(Clone)]
pub struct ListPriceService {
    ctx: Arc<Ctx>,
    written: Arc<Mutex<HashMap<Uuid, u64>>>,
}

impl ListPriceService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        ListPriceService {
            ctx,
            written: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn unchanged(&self, account: Uuid, print: u64) -> bool {
        let seen = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        seen.get(&account) == Some(&print)
    }

    fn remember(&self, account: Uuid, print: u64) {
        let mut seen = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        seen.insert(account, print);
    }

    /// The list prices of every account that is not deleted: the books of
    /// its plan history and of the plan it has before any change, in its
    /// mode. Returns how many rows were written.
    pub async fn sync(&self) -> AppResult<u64> {
        let versions = self.ctx.store.price_versions().await?;
        let mut books: HashMap<Uuid, BTreeSet<String>> = HashMap::new();
        for p in self.ctx.store.plan_history(None).await? {
            books.entry(p.account_id).or_default().insert(p.book);
        }
        let mut written = 0;
        for account in self.ctx.accounts.accounts().await? {
            if account.state == AccountState::Deleted {
                continue;
            }
            let mut own = books.remove(&account.id).unwrap_or_default();
            own.insert(implied_plan(&account).book);
            let rows = list_prices(account.id, account.mode, &own, &versions);
            let print = fingerprint(&rows);
            if self.unchanged(account.id, print) {
                continue;
            }
            written += self.ctx.store.save_list_prices(&rows).await?;
            self.remember(account.id, print);
        }
        Ok(written)
    }
}
