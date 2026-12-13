//! Billing access while suspended (business-spec tenancy rules, AC-TEN-03):
//! an account suspended for billing or at trial end still lets its
//! ACCOUNT_ADMINs call the operations openapi.yaml marks
//! `x-while-suspended` - their own identity, notices, billing, invoices,
//! credits, the payment method and choosing a plan - so they can pay or pick
//! a plan. Everything else stays PERMISSION_DENIED and no job is offered. A
//! suspension by a platform admin (no billing reason) keeps no exception.
//! tests/contract_guards.rs keeps WHILE_SUSPENDED_OPERATIONS equal to the
//! marks.

use chrono::{DateTime, Utc};

use super::AccountBillingOps;
use crate::application::tenancy::require_active;
use crate::domain::{Account, AccountStatus};
use lake_billing::domain::profile::BillingProfile;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// The operations an ACCOUNT_ADMIN of an account suspended for billing or
/// at trial end may still call (openapi `x-while-suspended: true`).
pub const WHILE_SUSPENDED_OPERATIONS: &[&str] = &[
    "getCurrentPrincipal",
    "listActiveNotices",
    "getAccountBilling",
    "listAccountInvoices",
    "getAccountInvoice",
    "listAccountCredits",
    "createPaymentMethodSession",
    "selectAccountPlan",
    "getAccountRatedUsage",
];

/// Whether the account is suspended by billing (an overdue invoice or the
/// trial's end) rather than by a platform admin: its billing profile names a
/// reason written at or after the suspension, so a reason left over from an
/// earlier billing suspension never excuses a later one by an admin.
pub fn suspended_by_billing(
    status: AccountStatus,
    suspended_at: Option<DateTime<Utc>>,
    profile: Option<&BillingProfile>,
) -> bool {
    let Some(p) = profile.filter(|p| p.suspended_for.is_some()) else {
        return false;
    };
    status == AccountStatus::Suspended && suspended_at.is_none_or(|at| p.updated_at >= at)
}

impl AccountBillingOps {
    /// The suspension check of every call of an account's principals: Ok
    /// for an account that serves calls; for one suspended by billing, Ok
    /// only for an ACCOUNT_ADMIN calling a WHILE_SUSPENDED_OPERATIONS
    /// operation; PERMISSION_DENIED otherwise. A support-access principal or
    /// a job token never gets the exception.
    pub async fn admit_while_suspended(
        &self,
        p: &Principal,
        account: &Account,
        operation: Option<&str>,
        job: bool,
    ) -> AppResult<()> {
        let denied = match require_active(account) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        let listed = operation.is_some_and(|op| WHILE_SUSPENDED_OPERATIONS.contains(&op));
        if !listed || job || p.support_staff().is_some() || p.tenant.account_id != account.id {
            return Err(denied);
        }
        let profile = self
            .core
            .deps
            .platform
            .billing
            .store
            .profile(account.id)
            .await?;
        if !suspended_by_billing(account.status, account.suspended_at, profile.as_ref()) {
            return Err(denied);
        }
        let g = self.core.guard("getAccountBilling", p).await?;
        match g
            .check(
                "check account ACCOUNT_ADMIN",
                AuthzKind::Account,
                account.id,
            )
            .await
        {
            Ok(()) => Ok(()),
            Err(AppError::PermissionDenied(_)) => Err(denied),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lake_billing::domain::dunning::SuspendReason;
    use uuid::Uuid;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn profile(reason: Option<SuspendReason>, updated: &str) -> BillingProfile {
        let mut p = BillingProfile::empty(Uuid::from_u128(1), t(updated));
        p.suspended_for = reason;
        p
    }

    // covers("AC-TEN-03")
    #[test]
    fn only_a_billing_suspension_keeps_the_billing_exception() {
        let at = Some(t("2026-12-10T00:00:00Z"));
        let billing = profile(Some(SuspendReason::Billing), "2026-12-10T00:00:00Z");
        let trial = profile(Some(SuspendReason::TrialEnded), "2026-12-10T00:00:01Z");
        let none = profile(None, "2026-12-10T00:00:01Z");
        let stale = profile(Some(SuspendReason::Billing), "2026-11-01T00:00:00Z");
        let suspended = AccountStatus::Suspended;
        assert!(suspended_by_billing(suspended, at, Some(&billing)));
        assert!(suspended_by_billing(suspended, at, Some(&trial)));
        assert!(
            !suspended_by_billing(suspended, at, Some(&none)),
            "platform admin"
        );
        assert!(!suspended_by_billing(suspended, at, None));
        assert!(
            !suspended_by_billing(suspended, at, Some(&stale)),
            "a reason older than the suspension is a leftover"
        );
        assert!(!suspended_by_billing(
            AccountStatus::Deleted,
            at,
            Some(&billing)
        ));
    }

    #[test]
    fn the_exception_covers_identity_notices_and_billing_only() {
        for op in WHILE_SUSPENDED_OPERATIONS {
            assert!(
                *op == "getCurrentPrincipal"
                    || *op == "listActiveNotices"
                    || op.contains("Account")
                    || op.contains("Payment"),
                "{op}"
            );
        }
        assert!(!WHILE_SUSPENDED_OPERATIONS.contains(&"listBudgets"));
    }
}
