//! Read models: an account's billing overview (its console's Billing
//! area), every account's billing line for the platform console, and
//! rated usage summed by day, account, workspace, meter, product or plan.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::Ctx;
use super::dunning::unpaid;
use crate::domain::alerts::Alert;
use crate::domain::budgets::BudgetScope;
use crate::domain::credits::Credit;
use crate::domain::invoices::{Invoice, cycle_of};
use crate::domain::plans::{PlanAssignment, PlanKind, plan_at};
use crate::domain::profile::BillingProfile;
use crate::ports::{AccountState, BillableAccount, RatedFilter, RatedGroup, RatedRow};
use lake_kernel::application::{AppError, AppResult};

/// Alerts an overview shows.
pub const OVERVIEW_ALERTS: usize = 20;
/// Default rated-usage window.
pub const DEFAULT_DAYS: i64 = 30;
/// Longest rated-usage window.
pub const MAX_DAYS: i64 = 400;

/// One account's billing, as its console and the platform show it.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountBilling {
    pub account: BillableAccount,
    pub plan: PlanAssignment,
    pub plan_history: Vec<PlanAssignment>,
    pub cycle: (DateTime<Utc>, DateTime<Utc>),
    /// Rated so far in the current cycle (before credits).
    pub month_to_date_micros: i64,
    pub currency: String,
    pub credits_remaining_micros: i64,
    pub balance_due_micros: i64,
    pub oldest_overdue_days: Option<i64>,
    pub profile: BillingProfile,
    pub trial_ends_at: Option<DateTime<Utc>>,
    pub alerts: Vec<Alert>,
    pub provider: &'static str,
}

fn credits_left(credits: &[Credit], now: DateTime<Utc>) -> i64 {
    credits
        .iter()
        .filter(|c| c.expires_at > now)
        .map(|c| c.remaining_micros)
        .sum()
}

fn dues(invoices: &[Invoice], now: DateTime<Utc>) -> (i64, Option<i64>) {
    let due = invoices.iter().map(Invoice::amount_due).sum();
    let oldest = invoices.iter().filter_map(|i| i.days_overdue(now)).max();
    (due, oldest)
}

/// A rated-usage request (getRatedUsage, getAccountRatedUsage).
#[derive(Clone, Debug, Default)]
pub struct RatedQuery {
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub groups: Vec<RatedGroup>,
    pub account_id: Option<Uuid>,
    pub workspace_id: Option<Uuid>,
    pub meter: Option<String>,
}

/// The group names of a comma-separated `group_by`.
pub fn parse_groups(raw: Option<&str>) -> AppResult<Vec<RatedGroup>> {
    let mut out = Vec::new();
    for part in raw
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let group = RatedGroup::ALL
            .into_iter()
            .find(|g| g.as_str() == part)
            .ok_or_else(|| {
                AppError::invalid(format!(
                    "INVALID_PARAMETER_VALUE: group_by {part:?} must be day, account, workspace, meter, product or plan"
                ))
            })?;
        if !out.contains(&group) {
            out.push(group);
        }
    }
    Ok(out)
}

#[derive(Clone)]
pub struct ViewService {
    ctx: Arc<Ctx>,
}

impl ViewService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        ViewService { ctx }
    }

    /// getAccountBilling (and the platform's account detail).
    pub async fn account(&self, id: Uuid) -> AppResult<AccountBilling> {
        let account = self.ctx.account(id).await?;
        let store = &self.ctx.store;
        let now = self.ctx.now();
        let mut history = store.plan_history(Some(id)).await?;
        history.sort_by_key(|p| (p.effective_from, p.set_at));
        let implied = super::prices::implied_plan(&account);
        let plan = plan_at(&history, &implied, now).clone();
        let cycle = cycle_of(now);
        let mtd = store.spent(id, &BudgetScope::Account, cycle).await?;
        let invoices = unpaid(&self.ctx, Some(id)).await?;
        let (balance, oldest) = dues(&invoices, now);
        let versions = store.price_versions().await?;
        let currency =
            crate::domain::price_book::version_at(&versions, &plan.book, account.mode, now)
                .map_or_else(
                    || self.ctx.settings.default_currency.clone(),
                    |v| v.currency.clone(),
                );
        let trial_ends_at = (plan.plan == PlanKind::Trial || account.state == AccountState::Trial)
            .then(|| account.created_at + Duration::days(self.ctx.settings.trial_days));
        Ok(AccountBilling {
            plan,
            plan_history: history,
            cycle,
            month_to_date_micros: mtd,
            currency,
            credits_remaining_micros: credits_left(&store.credits(Some(id)).await?, now),
            balance_due_micros: balance,
            oldest_overdue_days: oldest,
            profile: self.ctx.profile(id).await?,
            trial_ends_at,
            alerts: store.alerts(Some(id), OVERVIEW_ALERTS).await?,
            provider: self.ctx.provider.name(),
            account,
        })
    }

    /// listBillingAccounts: every account's plan, month to date, credits
    /// and balance (one store pass per area, not per account).
    pub async fn accounts(&self) -> AppResult<Vec<AccountLine>> {
        let now = self.ctx.now();
        let store = &self.ctx.store;
        let mtd = self.month_to_date().await?;
        let mut plans: HashMap<Uuid, Vec<PlanAssignment>> = HashMap::new();
        for p in store.plan_history(None).await? {
            plans.entry(p.account_id).or_default().push(p);
        }
        let mut credits: HashMap<Uuid, Vec<Credit>> = HashMap::new();
        for c in store.credits(None).await? {
            credits.entry(c.account_id).or_default().push(c);
        }
        let mut owing: HashMap<Uuid, Vec<Invoice>> = HashMap::new();
        for i in unpaid(&self.ctx, None).await? {
            owing.entry(i.account_id).or_default().push(i);
        }
        let profiles: HashMap<Uuid, BillingProfile> = store
            .profiles()
            .await?
            .into_iter()
            .map(|p| (p.account_id, p))
            .collect();
        let mut out = Vec::new();
        for account in self.ctx.accounts.accounts().await? {
            let implied = super::prices::implied_plan(&account);
            let history = plans.get(&account.id).map_or(&[][..], Vec::as_slice);
            let plan = plan_at(history, &implied, now).clone();
            let (balance, oldest) =
                dues(owing.get(&account.id).map_or(&[][..], Vec::as_slice), now);
            out.push(AccountLine {
                month_to_date_micros: mtd.get(&account.id).copied().unwrap_or(0),
                credits_remaining_micros: credits_left(
                    credits.get(&account.id).map_or(&[][..], Vec::as_slice),
                    now,
                ),
                balance_due_micros: balance,
                oldest_overdue_days: oldest,
                profile: profiles.get(&account.id).cloned(),
                plan,
                account,
            });
        }
        out.sort_by(|a, b| a.account.name.cmp(&b.account.name));
        Ok(out)
    }

    async fn month_to_date(&self) -> AppResult<HashMap<Uuid, i64>> {
        let (start, end) = cycle_of(self.ctx.now());
        let filter = RatedFilter {
            start,
            end,
            account_id: None,
            workspace_id: None,
            meter: None,
        };
        let rows = self
            .ctx
            .store
            .rated_summary(&filter, &[RatedGroup::Account])
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| r.account_id.map(|a| (a, r.amount_micros)))
            .collect())
    }

    /// Rated usage summed by the query's groups.
    pub async fn rated(&self, q: &RatedQuery) -> AppResult<(RatedFilter, Vec<RatedRow>)> {
        let end = q.end.unwrap_or_else(|| self.ctx.now());
        let start = q.start.unwrap_or(end - Duration::days(DEFAULT_DAYS));
        if end <= start || (end - start).num_days() > MAX_DAYS {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: the window must be positive and at most {MAX_DAYS} days"
            )));
        }
        if let Some(m) = &q.meter {
            crate::domain::meters::unit_of(m)?;
        }
        let filter = RatedFilter {
            start,
            end,
            account_id: q.account_id,
            workspace_id: q.workspace_id,
            meter: q.meter.clone(),
        };
        let rows = self.ctx.store.rated_summary(&filter, &q.groups).await?;
        Ok((filter, rows))
    }
}

/// One account in the platform's billing list.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountLine {
    pub account: BillableAccount,
    pub plan: PlanAssignment,
    pub month_to_date_micros: i64,
    pub credits_remaining_micros: i64,
    pub balance_due_micros: i64,
    pub oldest_overdue_days: Option<i64>,
    pub profile: Option<BillingProfile>,
}
