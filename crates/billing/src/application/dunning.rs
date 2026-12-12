//! Dunning and trials in the periodic pass, through the account lifecycle
//! (AccountDirectory): reminders, suspension at 30 days overdue (reason
//! billing) and reinstatement once paid or held by a BILLING_ADMIN; trial
//! credits, the trial-ending notice, and suspension when a trial ends
//! without a plan (reason trial_ended).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::Ctx;
use super::prices::implied_plan;
use crate::domain::alerts::{Alert, AlertKind, Severity};
use crate::domain::credits::{Credit, CreditKind};
use crate::domain::dunning::{
    SUSPEND_DAYS, SuspendReason, TrialStep, dunning_step, reminder, trial_step,
};
use crate::domain::invoices::{Invoice, InvoiceStatus};
use crate::domain::plans::{PlanKind, plan_at};
use crate::domain::profile::BillingProfile;
use crate::ports::{AccountState, BillableAccount, InvoiceFilter};
use lake_kernel::application::{AppError, AppResult};

/// What one dunning pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DunningReport {
    pub reminders: usize,
    pub suspended: usize,
    pub trials_ended: usize,
}

/// One unpaid invoice in the dunning queue.
#[derive(Clone, Debug, PartialEq)]
pub struct DunningEntry {
    pub invoice: Invoice,
    pub days_overdue: i64,
    pub hold_until: Option<DateTime<Utc>>,
    pub suspended_for: Option<SuspendReason>,
}

/// Open and past-due invoices of one account or all.
pub(crate) async fn unpaid(ctx: &Ctx, account: Option<Uuid>) -> AppResult<Vec<Invoice>> {
    let mut out = Vec::new();
    for status in [InvoiceStatus::Open, InvoiceStatus::PastDue] {
        let filter = InvoiceFilter {
            account_id: account,
            status: Some(status),
            limit: super::invoicing::MAX_INVOICES,
        };
        out.extend(ctx.store.invoices(&filter).await?);
    }
    Ok(out)
}

/// After a payment, a held dunning or a credit note: an account billing
/// suspended is reinstated once nothing of it is 30 days overdue.
pub(crate) async fn after_payment(ctx: &Ctx, account: Uuid) -> AppResult<()> {
    let mut profile = ctx.profile(account).await?;
    if profile.suspended_for != Some(SuspendReason::Billing) {
        return Ok(());
    }
    let now = ctx.now();
    let held = profile.dunning_hold_until.is_some_and(|h| h > now);
    let still_overdue = unpaid(ctx, Some(account))
        .await?
        .iter()
        .any(|i| i.days_overdue(now).is_some_and(|d| d >= SUSPEND_DAYS));
    if still_overdue && !held {
        return Ok(());
    }
    ctx.accounts
        .reinstate(account, AccountState::Active, "billing: paid or held")
        .await?;
    profile.suspended_for = None;
    profile.updated_at = now;
    ctx.store.save_profile(&profile).await
}

#[derive(Clone)]
pub struct DunningService {
    ctx: Arc<Ctx>,
}

impl DunningService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        DunningService { ctx }
    }

    async fn profiles(&self) -> AppResult<HashMap<Uuid, BillingProfile>> {
        Ok(self
            .ctx
            .store
            .profiles()
            .await?
            .into_iter()
            .map(|p| (p.account_id, p))
            .collect())
    }

    /// The periodic dunning and trial pass.
    pub async fn run(&self) -> AppResult<DunningReport> {
        let mut report = DunningReport::default();
        let profiles = self.profiles().await?;
        let now = self.ctx.now();
        let mut to_suspend = HashSet::new();
        for mut invoice in unpaid(&self.ctx, None).await? {
            let hold = profiles
                .get(&invoice.account_id)
                .and_then(|p| p.dunning_hold_until);
            let Some(step) = dunning_step(&invoice, now, hold) else {
                continue;
            };
            if step.mark_past_due {
                invoice.status = InvoiceStatus::PastDue;
                self.ctx.store.save_invoice(&invoice, None).await?;
            }
            for days in step.reminders {
                let alert = reminder(&invoice, days, self.ctx.new_id(), now);
                report.reminders += usize::from(self.ctx.store.insert_alert(&alert).await?);
            }
            if step.suspend {
                to_suspend.insert(invoice.account_id);
            }
        }
        for account in to_suspend {
            if self.suspend(account, SuspendReason::Billing).await? {
                report.suspended += 1;
            }
        }
        report.trials_ended = self.trials().await?;
        Ok(report)
    }

    /// Suspend through the lifecycle and remember why; false when the
    /// account was not trial or active (already suspended, closing...).
    pub async fn suspend(&self, account: Uuid, reason: SuspendReason) -> AppResult<bool> {
        let why = format!("billing: {}", reason.as_str());
        if !self.ctx.accounts.suspend(account, &why).await? {
            return Ok(false);
        }
        let mut profile = self.ctx.profile(account).await?;
        profile.suspended_for = Some(reason);
        profile.updated_at = self.ctx.now();
        self.ctx.store.save_profile(&profile).await?;
        let message = match reason {
            SuspendReason::Billing => {
                "The account is suspended: an invoice is 30 days overdue. Paying it reinstates the account."
            }
            SuspendReason::TrialEnded => {
                "The trial has ended. The account is suspended until it picks a plan."
            }
        };
        self.raise(
            account,
            (AlertKind::Dunning, Severity::Critical),
            message,
            &format!("suspended:{account}:{}", self.ctx.now().timestamp()),
        )
        .await?;
        Ok(true)
    }

    async fn raise(
        &self,
        account: Uuid,
        (kind, severity): (AlertKind, Severity),
        message: &str,
        key: &str,
    ) -> AppResult<bool> {
        let alert = Alert {
            id: self.ctx.new_id(),
            account_id: account,
            kind,
            severity,
            message: message.to_string(),
            dedupe_key: key.to_string(),
            created_at: self.ctx.now(),
        };
        self.ctx.store.insert_alert(&alert).await
    }

    /// Trial accounts: their credit once, the ending notice, and the
    /// suspension once the trial is over and they are still on the trial
    /// plan. Returns how many trials ended now.
    async fn trials(&self) -> AppResult<usize> {
        let mut ended = 0;
        for account in self.ctx.accounts.accounts().await? {
            if account.state != AccountState::Trial {
                continue;
            }
            self.ensure_trial_credit(&account).await?;
            let step = trial_step(
                account.created_at,
                self.ctx.settings.trial_days,
                self.ctx.now(),
            );
            match step {
                TrialStep::Running => {}
                TrialStep::EndingSoon(ends) => {
                    let msg = format!(
                        "The trial ends on {}. Pick a plan to keep the account running.",
                        ends.format("%Y-%m-%d")
                    );
                    let key = format!("trial:{}:ending", account.id);
                    self.raise(
                        account.id,
                        (AlertKind::Trial, Severity::Warning),
                        &msg,
                        &key,
                    )
                    .await?;
                }
                TrialStep::Ended(_) => {
                    if self.on_trial_plan(&account).await?
                        && self.suspend(account.id, SuspendReason::TrialEnded).await?
                    {
                        ended += 1;
                    }
                }
            }
        }
        Ok(ended)
    }

    async fn on_trial_plan(&self, account: &BillableAccount) -> AppResult<bool> {
        let history = self.ctx.store.plan_history(Some(account.id)).await?;
        let implied = implied_plan(account);
        Ok(plan_at(&history, &implied, self.ctx.now()).plan == PlanKind::Trial)
    }

    async fn ensure_trial_credit(&self, account: &BillableAccount) -> AppResult<()> {
        let amount = self.ctx.settings.trial_credit_micros;
        if amount <= 0 {
            return Ok(());
        }
        let credits = self.ctx.store.credits(Some(account.id)).await?;
        if credits.iter().any(|c| c.kind == CreditKind::Trial) {
            return Ok(());
        }
        let credit = Credit {
            id: self.ctx.new_id(),
            account_id: account.id,
            kind: CreditKind::Trial,
            amount_micros: amount,
            remaining_micros: amount,
            starts_at: account.created_at,
            expires_at: account.created_at + Duration::days(self.ctx.settings.trial_days),
            reason: "trial credit".into(),
            granted_by: "system".into(),
            granted_at: self.ctx.now(),
            commitment_id: None,
        };
        self.ctx.store.insert_credit(&credit).await
    }

    /// overrideDunning (BILLING_ADMIN): no suspension for this account
    /// until `until`; an account billing suspended is reinstated now.
    pub async fn hold(
        &self,
        account: Uuid,
        until: DateTime<Utc>,
        reason: &str,
    ) -> AppResult<BillingProfile> {
        self.ctx.account(account).await?;
        if until <= self.ctx.now() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: a dunning hold must end in the future",
            ));
        }
        let reason = crate::domain::bounded_text("reason", reason, 1, 500)?;
        let mut profile = self.ctx.profile(account).await?;
        profile.dunning_hold_until = Some(until);
        profile.dunning_hold_reason = Some(reason);
        profile.updated_at = self.ctx.now();
        self.ctx.store.save_profile(&profile).await?;
        after_payment(&self.ctx, account).await?;
        self.ctx.profile(account).await
    }

    /// getDunningQueue: unpaid invoices past due, most overdue first.
    pub async fn queue(&self) -> AppResult<Vec<DunningEntry>> {
        let profiles = self.profiles().await?;
        let now = self.ctx.now();
        let mut out = Vec::new();
        for invoice in unpaid(&self.ctx, None).await? {
            let Some(days) = invoice.days_overdue(now) else {
                continue;
            };
            let profile = profiles.get(&invoice.account_id);
            out.push(DunningEntry {
                hold_until: profile.and_then(|p| p.dunning_hold_until),
                suspended_for: profile.and_then(|p| p.suspended_for),
                invoice,
                days_overdue: days,
            });
        }
        out.sort_by_key(|e| std::cmp::Reverse(e.days_overdue));
        Ok(out)
    }
}
