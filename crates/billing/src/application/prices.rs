//! Price books and plans: versions are only ever added (a price change is
//! a new version from a future hour); a plan change takes effect at the
//! next hour and is kept as history, so past hours keep their plan.

use std::sync::Arc;

use uuid::Uuid;

use super::{Ctx, precondition};
use crate::domain::alerts::{Alert, AlertKind, Severity};
use crate::domain::dunning::SuspendReason;
use crate::domain::plans::{PlanAssignment, PlanChange, PlanKind, plan_at};
use crate::domain::price_book::{Author, NewPriceVersion, PriceVersion, new_version};
use crate::domain::seed::dev_price_books;
use crate::ports::{AccountState, BillableAccount};
use lake_kernel::application::{AppError, AppResult};

/// The plan an account has before any change was recorded.
pub(crate) fn implied_plan(account: &BillableAccount) -> PlanAssignment {
    PlanAssignment::implied(
        account.id,
        account.state == AccountState::Trial,
        account.created_at,
    )
}

#[derive(Clone)]
pub struct PriceService {
    ctx: Arc<Ctx>,
}

impl PriceService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        PriceService { ctx }
    }

    /// Insert the development price books when there are no books at all
    /// (dev only; the composition root decides). Returns how many.
    pub async fn seed_dev(&self) -> AppResult<usize> {
        if !self.ctx.store.price_versions().await?.is_empty() {
            return Ok(0);
        }
        let books = dev_price_books();
        for v in &books {
            self.ctx.store.insert_price_version(v).await?;
        }
        Ok(books.len())
    }

    /// Every version, by book, mode and version.
    pub async fn versions(&self) -> AppResult<Vec<PriceVersion>> {
        let mut out = self.ctx.store.price_versions().await?;
        out.sort_by(|a, b| (&a.book, a.mode, a.version).cmp(&(&b.book, b.mode, b.version)));
        Ok(out)
    }

    /// createPriceVersion: a new version of a book, from the next hour or later.
    pub async fn create_version(
        &self,
        request: &NewPriceVersion,
        by: &str,
    ) -> AppResult<PriceVersion> {
        let existing = self.ctx.store.price_versions().await?;
        let author = Author {
            id: self.ctx.new_id(),
            by,
            now: self.ctx.now(),
        };
        let version = new_version(request, &existing, &author)?;
        self.ctx.store.insert_price_version(&version).await?;
        Ok(version)
    }

    /// The account's plan now and its history (oldest first).
    pub async fn plan_of(
        &self,
        account: &BillableAccount,
    ) -> AppResult<(PlanAssignment, Vec<PlanAssignment>)> {
        let mut history = self.ctx.store.plan_history(Some(account.id)).await?;
        history.sort_by_key(|p| (p.effective_from, p.set_at));
        let implied = implied_plan(account);
        let now = plan_at(&history, &implied, self.ctx.now()).clone();
        Ok((now, history))
    }

    /// setAccountPlan (BILLING_ADMIN): from the next hour. The account's mode
    /// must have a version of the book, so its usage can be rated.
    pub async fn set_plan(
        &self,
        account_id: Uuid,
        plan: &str,
        book: Option<&str>,
        by: &str,
    ) -> AppResult<PlanAssignment> {
        let account = self.ctx.account(account_id).await?;
        if matches!(account.state, AccountState::Closing | AccountState::Deleted) {
            return Err(AppError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: account {} is closing or deleted",
                account.name
            )));
        }
        let change = PlanChange {
            plan: PlanKind::parse(plan)?,
            book,
            set_by: by,
        };
        let assignment =
            PlanAssignment::change(self.ctx.new_id(), account.id, &change, self.ctx.now())?;
        let versions = self.ctx.store.price_versions().await?;
        if !versions
            .iter()
            .any(|v| v.book == assignment.book && v.mode == account.mode)
        {
            return Err(precondition(crate::domain::invalid(format!(
                "price book {} has no {} version; create one first",
                assignment.book,
                account.mode.as_str()
            ))));
        }
        self.ctx.store.insert_plan(&assignment).await?;
        if assignment.plan != PlanKind::Trial {
            self.leave_trial(&account).await?;
        }
        Ok(assignment)
    }

    /// selectAccountPlan (ACCOUNT_ADMIN): a trial account picks
    /// pay-as-you-go, which needs a payment method on file; the other
    /// plans are set by our staff.
    pub async fn select_plan(
        &self,
        account_id: Uuid,
        plan: &str,
        by: &str,
    ) -> AppResult<PlanAssignment> {
        if PlanKind::parse(plan)? != PlanKind::PayAsYouGo {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: an account picks pay_as_you_go; committed and enterprise plans are arranged with us",
            ));
        }
        let profile = self.ctx.profile(account_id).await?;
        if profile.payment_method.is_none() {
            return Err(AppError::FailedPrecondition(
                "FAILED_PRECONDITION: add a payment method before picking pay_as_you_go".into(),
            ));
        }
        self.set_plan(account_id, plan, None, by).await
    }

    /// A trial account on a paid plan is active; one suspended because its
    /// trial ended is reinstated.
    async fn leave_trial(&self, account: &BillableAccount) -> AppResult<()> {
        let directory = &self.ctx.accounts;
        let mut profile = self.ctx.profile(account.id).await?;
        if profile.suspended_for == Some(SuspendReason::TrialEnded) {
            directory
                .reinstate(
                    account.id,
                    AccountState::Active,
                    "billing: a plan was picked",
                )
                .await?;
            profile.suspended_for = None;
            profile.updated_at = self.ctx.now();
            self.ctx.store.save_profile(&profile).await?;
        } else {
            directory.end_trial(account.id).await?;
        }
        let alert = Alert {
            id: self.ctx.new_id(),
            account_id: account.id,
            kind: AlertKind::Trial,
            severity: Severity::Info,
            message: "The account is on a paid plan from the next hour.".into(),
            dedupe_key: format!("plan:{}:{}", account.id, self.ctx.now().timestamp()),
            created_at: self.ctx.now(),
        };
        self.ctx.store.insert_alert(&alert).await?;
        Ok(())
    }
}
