//! The rating job: usage records past the cursor become rated lines with
//! the plan and price version in force at their hour. A line's id is its
//! usage record's and the cursor moves in the same transaction as the
//! lines, so the job is idempotent and safe to re-run. Re-rating a window
//! rewrites only lines no invoice has taken yet.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Ctx;
use super::prices::implied_plan;
use crate::domain::meters::Mode;
use crate::domain::plans::PlanAssignment;
use crate::domain::price_book::PriceVersion;
use crate::domain::rating::{AccountRating, RatedLine, UsageLine, rate};
use crate::ports::{AccountState, BillableAccount};
use lake_kernel::application::{AppError, AppResult};

/// Usage records rated per store round trip.
pub const BATCH: usize = 2_000;
/// The longest window one re-rating covers.
pub const MAX_RERATE_DAYS: i64 = 400;

/// What one rating run reads once: prices, plans and accounts.
struct RatingBook {
    versions: Vec<PriceVersion>,
    plans: HashMap<Uuid, Vec<PlanAssignment>>,
    accounts: HashMap<Uuid, BillableAccount>,
}

impl RatingBook {
    async fn load(ctx: &Ctx) -> AppResult<Self> {
        let mut plans: HashMap<Uuid, Vec<PlanAssignment>> = HashMap::new();
        for p in ctx.store.plan_history(None).await? {
            plans.entry(p.account_id).or_default().push(p);
        }
        let accounts = ctx
            .accounts
            .accounts()
            .await?
            .into_iter()
            .map(|a| (a.id, a))
            .collect();
        Ok(RatingBook {
            versions: ctx.store.price_versions().await?,
            plans,
            accounts,
        })
    }

    /// An account the registry no longer lists is rated as a saas
    /// pay-as-you-go account, so its usage is never dropped.
    fn account(&self, id: Uuid, hour: DateTime<Utc>) -> BillableAccount {
        self.accounts
            .get(&id)
            .cloned()
            .unwrap_or_else(|| BillableAccount {
                id,
                name: id.to_string(),
                mode: Mode::Saas,
                state: AccountState::Active,
                created_at: hour,
            })
    }

    fn rate_all(&self, lines: &[UsageLine], now: DateTime<Utc>) -> Vec<RatedLine> {
        let mut out = Vec::with_capacity(lines.len());
        for line in lines {
            let account = self.account(line.account_id, line.usage_hour);
            let implied = implied_plan(&account);
            let plans = self.plans.get(&account.id).map_or(&[][..], Vec::as_slice);
            let ctx = AccountRating {
                mode: account.mode,
                plans,
                implied: &implied,
                versions: &self.versions,
            };
            out.push(rate(line, &ctx, now));
        }
        out
    }
}

#[derive(Clone)]
pub struct RatingService {
    ctx: Arc<Ctx>,
}

impl RatingService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        RatingService { ctx }
    }

    /// Rate every usage record past the cursor; returns how many lines
    /// were new.
    pub async fn run(&self) -> AppResult<u64> {
        let store = &self.ctx.store;
        let mut cursor = store.rating_cursor().await?;
        let mut book: Option<RatingBook> = None;
        let mut total = 0;
        loop {
            let lines = store.usage_after(cursor, BATCH).await?;
            let Some(last) = lines.last().map(|l| l.seq) else {
                break;
            };
            if book.is_none() {
                book = Some(RatingBook::load(&self.ctx).await?);
            }
            let rated = book
                .as_ref()
                .map(|b| b.rate_all(&lines, self.ctx.now()))
                .unwrap_or_default();
            total += store.save_rated(&rated, last).await?;
            cursor = last;
            if lines.len() < BATCH {
                break;
            }
        }
        Ok(total)
    }

    /// rerateUsage (BILLING_ADMIN): rate `[from, to)` again with the
    /// versions in force at each hour; lines already on an invoice stay.
    pub async fn rerate(
        &self,
        account: Option<Uuid>,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<u64> {
        if to <= from || (to - from).num_days() > MAX_RERATE_DAYS {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: the window must be positive and at most {MAX_RERATE_DAYS} days"
            )));
        }
        let book = RatingBook::load(&self.ctx).await?;
        let store = &self.ctx.store;
        let mut after = 0;
        let mut total = 0;
        loop {
            let lines = store
                .usage_between(account, (from, to), after, BATCH)
                .await?;
            let Some(last) = lines.last().map(|l| l.seq) else {
                break;
            };
            total += store.rerate(&book.rate_all(&lines, self.ctx.now())).await?;
            after = last;
            if lines.len() < BATCH {
                break;
            }
        }
        Ok(total)
    }
}
