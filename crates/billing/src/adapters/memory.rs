//! An in-memory billing store with the Postgres store's semantics (rated
//! lines keyed by usage record, one invoice per account and cycle, alerts
//! and webhooks deduplicated). For unit tests here and in crates/metastore.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use uuid::Uuid;

use crate::domain::alerts::Alert;
use crate::domain::budgets::{Budget, BudgetScope};
use crate::domain::credits::{Commitment, Credit};
use crate::domain::invoices::{CreditNote, Invoice};
use crate::domain::plans::PlanAssignment;
use crate::domain::price_book::{PriceVersion, key_text};
use crate::domain::profile::BillingProfile;
use crate::domain::rating::{RatedLine, UsageLine};
use crate::ports::{
    BillingProfileStore, BudgetStore, CreditStore, PriceBookStore, RatedFilter, RatedGroup,
    RatedLedger, RatedRow, UsageFeed,
};
use lake_kernel::application::{AppError, AppResult};

mod invoices;
mod list_prices;

#[derive(Default)]
struct State {
    versions: Vec<PriceVersion>,
    plans: Vec<PlanAssignment>,
    usage: Vec<UsageLine>,
    rated: BTreeMap<Uuid, RatedLine>,
    cursor: i64,
    invoices: BTreeMap<Uuid, Invoice>,
    notes: Vec<CreditNote>,
    credits: Vec<Credit>,
    commitments: Vec<Commitment>,
    budgets: BTreeMap<Uuid, Budget>,
    profiles: BTreeMap<Uuid, BillingProfile>,
    alerts: Vec<Alert>,
    webhooks: HashSet<(String, String)>,
    /// price_id -> (export cursor, row).
    list_prices: BTreeMap<Uuid, (i64, crate::domain::list_prices::ListPrice)>,
    list_seq: i64,
}

#[derive(Default)]
pub struct MemBillingStore {
    state: Mutex<State>,
}

impl MemBillingStore {
    pub fn new() -> Self {
        MemBillingStore::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Append usage records (tests stand in for the metering rollup).
    pub fn push_usage(&self, lines: &[UsageLine]) {
        self.lock().usage.extend_from_slice(lines);
    }

    /// Every alert raised so far, oldest first.
    pub fn all_alerts(&self) -> Vec<Alert> {
        self.lock().alerts.clone()
    }

    /// Every rated line.
    pub fn all_rated(&self) -> Vec<RatedLine> {
        self.lock().rated.values().cloned().collect()
    }
}

#[async_trait]
impl PriceBookStore for MemBillingStore {
    async fn price_versions(&self) -> AppResult<Vec<PriceVersion>> {
        Ok(self.lock().versions.clone())
    }

    async fn insert_price_version(&self, version: &PriceVersion) -> AppResult<()> {
        let mut s = self.lock();
        let taken = s.versions.iter().any(|v| {
            v.id == version.id
                || (v.book == version.book
                    && v.mode == version.mode
                    && v.version == version.version)
        });
        if taken {
            return Err(AppError::AlreadyExists(
                "ALREADY_EXISTS: that price book version exists".into(),
            ));
        }
        s.versions.push(version.clone());
        Ok(())
    }

    async fn plan_history(&self, account: Option<Uuid>) -> AppResult<Vec<PlanAssignment>> {
        let s = self.lock();
        Ok(s.plans
            .iter()
            .filter(|p| account.is_none_or(|a| p.account_id == a))
            .cloned()
            .collect())
    }

    async fn insert_plan(&self, plan: &PlanAssignment) -> AppResult<()> {
        self.lock().plans.push(plan.clone());
        Ok(())
    }
}

#[async_trait]
impl UsageFeed for MemBillingStore {
    async fn usage_after(&self, after: i64, limit: usize) -> AppResult<Vec<UsageLine>> {
        let s = self.lock();
        let mut out: Vec<UsageLine> = s.usage.iter().filter(|u| u.seq > after).cloned().collect();
        out.sort_by_key(|u| u.seq);
        out.truncate(limit);
        Ok(out)
    }

    async fn usage_between(
        &self,
        account: Option<Uuid>,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
        after: i64,
        limit: usize,
    ) -> AppResult<Vec<UsageLine>> {
        let s = self.lock();
        let mut out: Vec<UsageLine> = s
            .usage
            .iter()
            .filter(|u| u.seq > after && u.usage_hour >= from && u.usage_hour < to)
            .filter(|u| account.is_none_or(|a| u.account_id == a))
            .cloned()
            .collect();
        out.sort_by_key(|u| u.seq);
        out.truncate(limit);
        Ok(out)
    }
}

fn in_scope(line: &RatedLine, scope: &BudgetScope) -> bool {
    match scope {
        BudgetScope::Account => true,
        BudgetScope::Workspace(w) => line.workspace_id == Some(*w),
        BudgetScope::Tag { key, value } => {
            line.tags.get(key).is_some_and(|v| key_text(v) == *value)
        }
    }
}

type RowKey = (
    Option<DateTime<Utc>>,
    Option<Uuid>,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn row_key(r: &RatedLine, groups: &[RatedGroup]) -> RowKey {
    let has = |g| groups.contains(&g);
    (
        has(RatedGroup::Day).then(|| {
            r.usage_hour
                .duration_trunc(TimeDelta::days(1))
                .unwrap_or(r.usage_hour)
        }),
        has(RatedGroup::Account).then_some(r.account_id),
        r.workspace_id.filter(|_| has(RatedGroup::Workspace)),
        has(RatedGroup::Meter).then(|| r.meter.clone()),
        r.product.clone().filter(|_| has(RatedGroup::Product)),
        has(RatedGroup::Plan).then(|| r.plan.as_str().to_string()),
    )
}

#[async_trait]
impl RatedLedger for MemBillingStore {
    async fn rating_cursor(&self) -> AppResult<i64> {
        Ok(self.lock().cursor)
    }

    async fn save_rated(&self, lines: &[RatedLine], cursor: i64) -> AppResult<u64> {
        let mut s = self.lock();
        let mut new = 0;
        for l in lines {
            if let std::collections::btree_map::Entry::Vacant(slot) =
                s.rated.entry(l.usage_record_id)
            {
                slot.insert(l.clone());
                new += 1;
            }
        }
        s.cursor = s.cursor.max(cursor);
        Ok(new)
    }

    async fn rerate(&self, lines: &[RatedLine]) -> AppResult<u64> {
        let mut s = self.lock();
        let mut written = 0;
        for l in lines {
            let billed = s
                .rated
                .get(&l.usage_record_id)
                .is_some_and(|r| r.invoice_id.is_some());
            if !billed {
                s.rated.insert(l.usage_record_id, l.clone());
                written += 1;
            }
        }
        Ok(written)
    }

    async fn unbilled(&self, account: Uuid, before: DateTime<Utc>) -> AppResult<Vec<RatedLine>> {
        let s = self.lock();
        Ok(s.rated
            .values()
            .filter(|r| r.account_id == account && r.invoice_id.is_none() && r.usage_hour < before)
            .cloned()
            .collect())
    }

    async fn rated_summary(
        &self,
        filter: &RatedFilter,
        groups: &[RatedGroup],
    ) -> AppResult<Vec<RatedRow>> {
        let s = self.lock();
        let mut rows: BTreeMap<RowKey, RatedRow> = BTreeMap::new();
        let lines = s.rated.values().filter(|r| {
            r.usage_hour >= filter.start
                && r.usage_hour < filter.end
                && filter.account_id.is_none_or(|a| r.account_id == a)
                && filter
                    .workspace_id
                    .is_none_or(|w| r.workspace_id == Some(w))
                && filter.meter.as_ref().is_none_or(|m| &r.meter == m)
        });
        for r in lines {
            let key = row_key(r, groups);
            let row = rows.entry(key.clone()).or_insert_with(|| RatedRow {
                day: key.0,
                account_id: key.1,
                workspace_id: key.2,
                meter: key.3.clone(),
                unit: key.3.as_ref().map(|_| r.unit.clone()),
                product: key.4.clone(),
                plan: key.5.clone(),
                quantity: 0.0,
                amount_micros: 0,
                lines: 0,
            });
            row.quantity += r.quantity;
            row.amount_micros += r.amount_micros;
            row.lines += 1;
        }
        Ok(rows.into_values().collect())
    }

    async fn spent(
        &self,
        account: Uuid,
        scope: &BudgetScope,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<i64> {
        let s = self.lock();
        Ok(s.rated
            .values()
            .filter(|r| r.account_id == account && r.usage_hour >= from && r.usage_hour < to)
            .filter(|r| in_scope(r, scope))
            .map(|r| r.amount_micros)
            .sum())
    }
}

#[async_trait]
impl CreditStore for MemBillingStore {
    async fn credits(&self, account: Option<Uuid>) -> AppResult<Vec<Credit>> {
        let s = self.lock();
        let mut out: Vec<Credit> = s
            .credits
            .iter()
            .filter(|c| account.is_none_or(|a| c.account_id == a))
            .cloned()
            .collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.granted_at));
        Ok(out)
    }

    async fn insert_credit(&self, credit: &Credit) -> AppResult<()> {
        self.lock().credits.push(credit.clone());
        Ok(())
    }

    async fn commitments(&self, account: Option<Uuid>) -> AppResult<Vec<Commitment>> {
        let s = self.lock();
        Ok(s.commitments
            .iter()
            .filter(|c| account.is_none_or(|a| c.account_id == a))
            .cloned()
            .collect())
    }

    async fn insert_commitment(
        &self,
        commitment: &Commitment,
        credit: Option<&Credit>,
    ) -> AppResult<()> {
        let mut s = self.lock();
        s.commitments.push(commitment.clone());
        if let Some(c) = credit {
            s.credits.push(c.clone());
        }
        Ok(())
    }
}

#[async_trait]
impl BudgetStore for MemBillingStore {
    async fn budgets(&self, account: Option<Uuid>) -> AppResult<Vec<Budget>> {
        let s = self.lock();
        Ok(s.budgets
            .values()
            .filter(|b| account.is_none_or(|a| b.account_id == a))
            .cloned()
            .collect())
    }

    async fn budget(&self, id: Uuid) -> AppResult<Option<Budget>> {
        Ok(self.lock().budgets.get(&id).cloned())
    }

    async fn save_budget(&self, budget: &Budget) -> AppResult<()> {
        self.lock().budgets.insert(budget.id, budget.clone());
        Ok(())
    }

    async fn delete_budget(&self, account: Uuid, id: Uuid) -> AppResult<bool> {
        let mut s = self.lock();
        if s.budgets.get(&id).is_none_or(|b| b.account_id != account) {
            return Ok(false);
        }
        s.budgets.remove(&id);
        Ok(true)
    }
}

#[async_trait]
impl BillingProfileStore for MemBillingStore {
    async fn profile(&self, account: Uuid) -> AppResult<Option<BillingProfile>> {
        Ok(self.lock().profiles.get(&account).cloned())
    }

    async fn profiles(&self) -> AppResult<Vec<BillingProfile>> {
        Ok(self.lock().profiles.values().cloned().collect())
    }

    async fn save_profile(&self, profile: &BillingProfile) -> AppResult<()> {
        self.lock()
            .profiles
            .insert(profile.account_id, profile.clone());
        Ok(())
    }

    async fn profile_by_customer(
        &self,
        provider: &str,
        customer_ref: &str,
    ) -> AppResult<Option<BillingProfile>> {
        let s = self.lock();
        Ok(s.profiles
            .values()
            .find(|p| p.customer_at(provider) == Some(customer_ref))
            .cloned())
    }

    async fn insert_alert(&self, alert: &Alert) -> AppResult<bool> {
        let mut s = self.lock();
        if s.alerts.iter().any(|a| a.dedupe_key == alert.dedupe_key) {
            return Ok(false);
        }
        s.alerts.push(alert.clone());
        Ok(true)
    }

    async fn alerts(&self, account: Option<Uuid>, limit: usize) -> AppResult<Vec<Alert>> {
        let s = self.lock();
        let mut out: Vec<Alert> = s
            .alerts
            .iter()
            .filter(|a| account.is_none_or(|x| a.account_id == x))
            .cloned()
            .collect();
        out.reverse();
        out.truncate(limit);
        Ok(out)
    }

    async fn record_webhook(
        &self,
        provider: &str,
        event_id: &str,
        _kind: &str,
        _at: DateTime<Utc>,
    ) -> AppResult<bool> {
        Ok(self
            .lock()
            .webhooks
            .insert((provider.to_string(), event_id.to_string())))
    }
}
