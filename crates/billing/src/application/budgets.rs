//! Budgets (ACCOUNT_ADMIN) and their evaluation in the periodic pass: an
//! alert per threshold crossing per cycle (AC-BILL-03), and the hard cap's
//! state per cycle. The cap's state is evaluated after each rating run and
//! whenever a budget is written (so a raised or uncapped budget releases
//! at once); compute starts read it through `caps::HardCaps`.

use std::sync::Arc;

use uuid::Uuid;

use super::Ctx;
use crate::domain::alerts::{Alert, AlertKind, Severity};
use crate::domain::budgets::{Budget, BudgetDraft};
use crate::domain::invoices::cycle_of;
use crate::domain::money::format;
use lake_kernel::application::{AppError, AppResult, Missing};

/// Most budgets per account.
pub const MAX_BUDGETS: usize = 50;

/// A budget with what its scope spent in the current cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetStatus {
    pub budget: Budget,
    pub spent_micros: i64,
    /// The hard cap is reached in the current cycle.
    pub capped: bool,
}

#[derive(Clone)]
pub struct BudgetService {
    ctx: Arc<Ctx>,
}

impl BudgetService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        BudgetService { ctx }
    }

    async fn status(&self, budget: Budget) -> AppResult<BudgetStatus> {
        let period = cycle_of(self.ctx.now());
        let spent = self
            .ctx
            .store
            .spent(budget.account_id, &budget.scope, period)
            .await?;
        let capped = budget.capped_cycle == Some(period.0);
        Ok(BudgetStatus {
            budget,
            spent_micros: spent,
            capped,
        })
    }

    /// listBudgets: the account's budgets with this cycle's spend.
    pub async fn list(&self, account: Uuid) -> AppResult<Vec<BudgetStatus>> {
        let mut out = Vec::new();
        for b in self.ctx.store.budgets(Some(account)).await? {
            out.push(self.status(b).await?);
        }
        out.sort_by(|a, b| a.budget.name.cmp(&b.budget.name));
        Ok(out)
    }

    /// createBudget.
    pub async fn create(
        &self,
        account: Uuid,
        draft: &BudgetDraft,
        by: &str,
    ) -> AppResult<BudgetStatus> {
        if self.ctx.store.budgets(Some(account)).await?.len() >= MAX_BUDGETS {
            return Err(AppError::ResourceExhausted(format!(
                "RESOURCE_EXHAUSTED: an account has at most {MAX_BUDGETS} budgets"
            )));
        }
        let budget = Budget::new((self.ctx.new_id(), account), draft, by, self.ctx.now())?;
        self.save_evaluated(budget).await
    }

    /// Save a new or changed budget with its cap evaluated on this cycle's
    /// spend, so a start sees the cap (or its release) at once.
    async fn save_evaluated(&self, mut budget: Budget) -> AppResult<BudgetStatus> {
        let period = cycle_of(self.ctx.now());
        let spent = self
            .ctx
            .store
            .spent(budget.account_id, &budget.scope, period)
            .await?;
        budget.capped_cycle = budget.cap_reached(spent).then_some(period.0);
        self.ctx.store.save_budget(&budget).await?;
        Ok(BudgetStatus {
            capped: budget.capped_cycle.is_some(),
            budget,
            spent_micros: spent,
        })
    }

    async fn owned(&self, account: Uuid, id: Uuid) -> AppResult<Budget> {
        self.ctx
            .store
            .budget(id)
            .await?
            .filter(|b| b.account_id == account)
            .ok_or_else(|| AppError::not_found(Missing::Object("budget"), id))
    }

    /// updateBudget: replaces its settings; its alerts start afresh.
    pub async fn update(
        &self,
        account: Uuid,
        id: Uuid,
        draft: &BudgetDraft,
    ) -> AppResult<BudgetStatus> {
        let mut budget = self.owned(account, id).await?;
        budget.apply(draft, self.ctx.now())?;
        self.save_evaluated(budget).await
    }

    /// deleteBudget.
    pub async fn delete(&self, account: Uuid, id: Uuid) -> AppResult<()> {
        if !self.ctx.store.delete_budget(account, id).await? {
            return Err(AppError::not_found(Missing::Object("budget"), id));
        }
        Ok(())
    }

    /// The periodic evaluation; returns how many alerts were raised.
    pub async fn evaluate(&self) -> AppResult<usize> {
        let mut raised = 0;
        for budget in self.ctx.store.budgets(None).await? {
            raised += self.evaluate_one(budget).await?;
        }
        Ok(raised)
    }

    async fn evaluate_one(&self, mut budget: Budget) -> AppResult<usize> {
        let now = self.ctx.now();
        let period = cycle_of(now);
        let spent = self
            .ctx
            .store
            .spent(budget.account_id, &budget.scope, period)
            .await?;
        let mut raised = 0;
        for threshold in budget.crossed(spent) {
            let alert = self.alert(&budget, threshold, spent);
            raised += usize::from(self.ctx.store.insert_alert(&alert).await?);
        }
        let capped = budget.cap_reached(spent).then_some(period.0);
        if budget.capped_cycle != capped {
            budget.capped_cycle = capped;
            self.ctx.store.save_budget(&budget).await?;
        }
        Ok(raised)
    }

    fn alert(&self, budget: &Budget, threshold: u32, spent: i64) -> Alert {
        let cycle = cycle_of(self.ctx.now()).0;
        let capped = budget.hard_cap && threshold >= 100;
        let tail = if capped {
            " Its hard cap is reached: starting a stopped compute in its scope is refused until the next cycle or until the budget is raised."
        } else {
            ""
        };
        Alert {
            id: self.ctx.new_id(),
            account_id: budget.account_id,
            kind: AlertKind::Budget,
            severity: if threshold >= 100 {
                Severity::Critical
            } else {
                Severity::Warning
            },
            message: format!(
                "Budget {} reached {threshold}% ({} of {}) this month.{tail}",
                budget.name,
                format(spent),
                format(budget.amount_micros)
            ),
            dedupe_key: budget.alert_key(cycle, threshold),
            created_at: self.ctx.now(),
        }
    }
}
