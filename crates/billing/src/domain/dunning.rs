//! Dunning and the trial's end (platform_operations.billing and
//! pricing.plans): an unpaid invoice turns past due after its due date,
//! reminds the account's admins at 1, 7 and 14 days (14 days warns of the
//! suspension), and at 30 days suspends the account (reason billing) until
//! it is paid or a BILLING_ADMIN holds dunning. A trial ends after its
//! days; the account is suspended until it picks a plan.

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::alerts::{Alert, AlertKind, Severity};
use super::invalid;
use super::invoices::Invoice;
use super::money::format;
use lake_kernel::domain::DomainError;

/// Days overdue at which the account's admins are reminded.
pub const REMINDER_DAYS: [i64; 3] = [1, 7, 14];
/// Days overdue at which the reminder warns of the suspension.
pub const WARNING_DAYS: i64 = 14;
/// Days overdue at which the account is suspended.
pub const SUSPEND_DAYS: i64 = 30;
/// Days before a trial ends that its admins are told.
pub const TRIAL_NOTICE_DAYS: i64 = 7;

/// Why billing suspended an account; only billing lifts what it set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspendReason {
    Billing,
    TrialEnded,
}

impl SuspendReason {
    pub fn as_str(self) -> &'static str {
        match self {
            SuspendReason::Billing => "billing",
            SuspendReason::TrialEnded => "trial_ended",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "billing" => Ok(SuspendReason::Billing),
            "trial_ended" => Ok(SuspendReason::TrialEnded),
            other => Err(invalid(format!("{other:?} is not a suspension reason"))),
        }
    }
}

/// What the dunning pass does about one unpaid invoice now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DunningStep {
    pub mark_past_due: bool,
    /// Reminder days reached (each alerts once).
    pub reminders: Vec<i64>,
    pub suspend: bool,
}

/// The dunning step of `invoice` at `now`; a hold until a later time
/// keeps reminders but never suspends.
pub fn dunning_step(
    invoice: &Invoice,
    now: DateTime<Utc>,
    hold_until: Option<DateTime<Utc>>,
) -> Option<DunningStep> {
    let days = invoice.days_overdue(now)?;
    let held = hold_until.is_some_and(|h| h > now);
    Some(DunningStep {
        mark_past_due: invoice.status == super::invoices::InvoiceStatus::Open,
        reminders: REMINDER_DAYS.into_iter().filter(|d| days >= *d).collect(),
        suspend: days >= SUSPEND_DAYS && !held,
    })
}

/// The reminder alert of `invoice` at `days` overdue.
pub fn reminder(invoice: &Invoice, days: i64, id: Uuid, now: DateTime<Utc>) -> Alert {
    let due = format(invoice.amount_due());
    let (severity, message) = if days >= WARNING_DAYS {
        (
            Severity::Critical,
            format!(
                "Invoice {} ({due} {}) is {days} days overdue. The account will be suspended at {SUSPEND_DAYS} days overdue until it is paid.",
                invoice.number,
                invoice.currency.to_ascii_uppercase()
            ),
        )
    } else {
        (
            Severity::Warning,
            format!(
                "Invoice {} ({due} {}) is {days} days overdue.",
                invoice.number,
                invoice.currency.to_ascii_uppercase()
            ),
        )
    };
    Alert {
        id,
        account_id: invoice.account_id,
        kind: AlertKind::Dunning,
        severity,
        message,
        dedupe_key: format!("dunning:{}:{days}", invoice.id),
        created_at: now,
    }
}

/// Where a trial stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrialStep {
    Running,
    EndingSoon(DateTime<Utc>),
    Ended(DateTime<Utc>),
}

/// The trial of an account created at `created_at`.
pub fn trial_step(created_at: DateTime<Utc>, trial_days: i64, now: DateTime<Utc>) -> TrialStep {
    let ends = created_at + Duration::days(trial_days);
    if now >= ends {
        TrialStep::Ended(ends)
    } else if now >= ends - Duration::days(TRIAL_NOTICE_DAYS) {
        TrialStep::EndingSoon(ends)
    } else {
        TrialStep::Running
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::invoices::InvoiceStatus;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn open_invoice(due: &str) -> Invoice {
        Invoice {
            id: Uuid::from_u128(1),
            account_id: Uuid::from_u128(2),
            number: "NL-202611-00000000".into(),
            period_start: t("2026-11-01T00:00:00Z"),
            period_end: t("2026-12-01T00:00:00Z"),
            status: InvoiceStatus::Open,
            currency: "usd".into(),
            subtotal_micros: 10_000_000,
            credits_micros: 0,
            adjustments_micros: 0,
            total_micros: 10_000_000,
            credited_micros: 0,
            created_at: t("2026-12-01T06:00:00Z"),
            review_ends_at: t("2026-12-04T06:00:00Z"),
            finalized_at: Some(t("2026-12-04T06:00:00Z")),
            due_at: Some(t(due)),
            paid_at: None,
            provider_invoice_id: None,
            provider_url: None,
            lines: vec![],
        }
    }

    // covers("AC-BILL-03")
    #[test]
    fn thirty_days_overdue_suspends_unless_held() {
        let inv = open_invoice("2026-12-18T06:00:00Z");
        assert_eq!(dunning_step(&inv, t("2026-12-18T05:00:00Z"), None), None);
        let at14 = dunning_step(&inv, t("2027-01-01T07:00:00Z"), None).unwrap();
        assert_eq!(at14.reminders, vec![1, 7, 14]);
        assert!(at14.mark_past_due && !at14.suspend);
        let at30 = t("2027-01-17T07:00:00Z");
        assert!(dunning_step(&inv, at30, None).unwrap().suspend);
        let hold = Some(t("2027-02-01T00:00:00Z"));
        assert!(!dunning_step(&inv, at30, hold).unwrap().suspend);
        let warn = reminder(&inv, 14, Uuid::from_u128(9), at30);
        assert_eq!(warn.severity, Severity::Critical);
        assert_eq!(warn.dedupe_key, format!("dunning:{}:14", inv.id));
    }

    #[test]
    fn trials_end_after_their_days() {
        let created = t("2026-11-01T00:00:00Z");
        assert_eq!(
            trial_step(created, 30, t("2026-11-10T00:00:00Z")),
            TrialStep::Running
        );
        assert!(matches!(
            trial_step(created, 30, t("2026-11-25T00:00:00Z")),
            TrialStep::EndingSoon(_)
        ));
        assert_eq!(
            trial_step(created, 30, t("2026-12-01T00:00:00Z")),
            TrialStep::Ended(t("2026-12-01T00:00:00Z"))
        );
    }
}
