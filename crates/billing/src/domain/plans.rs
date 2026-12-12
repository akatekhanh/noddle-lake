//! Plans (platform_operations.pricing.plans) and each account's plan
//! history: a plan change takes effect at the next hour, so the hour a
//! usage record falls in always has exactly one plan and price book.

use chrono::{DateTime, Duration, DurationRound, Utc};
use uuid::Uuid;

use super::invalid;
use lake_kernel::domain::DomainError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlanKind {
    Trial,
    PayAsYouGo,
    Committed,
    Enterprise,
}

impl PlanKind {
    pub const ALL: [PlanKind; 4] = [
        PlanKind::Trial,
        PlanKind::PayAsYouGo,
        PlanKind::Committed,
        PlanKind::Enterprise,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PlanKind::Trial => "trial",
            PlanKind::PayAsYouGo => "pay_as_you_go",
            PlanKind::Committed => "committed",
            PlanKind::Enterprise => "enterprise",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        PlanKind::ALL
            .into_iter()
            .find(|p| p.as_str() == raw.trim())
            .ok_or_else(|| {
                invalid(format!(
                    "plan must be trial, pay_as_you_go, committed or enterprise (got {raw:?})"
                ))
            })
    }

    /// The standard price book of the plan; an enterprise account has a
    /// custom one instead.
    pub fn standard_book(self) -> &'static str {
        self.as_str()
    }
}

/// A price book code: 2 to 64 of `a-z 0-9 _ - .`.
pub fn book_code(raw: &str) -> Result<String, DomainError> {
    let code = raw.trim();
    let ok = (2..=64).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b));
    if !ok {
        return Err(invalid(format!(
            "price book code {raw:?} must be 2 to 64 lowercase letters, digits, '_', '-' or '.'"
        )));
    }
    Ok(code.to_string())
}

/// The start of the hour after `now`: when a plan change takes effect.
pub fn next_hour(now: DateTime<Utc>) -> DateTime<Utc> {
    now.duration_trunc(Duration::hours(1)).unwrap_or(now) + Duration::hours(1)
}

/// One entry of an account's plan history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanAssignment {
    pub id: Uuid,
    pub account_id: Uuid,
    pub plan: PlanKind,
    /// The price book the account is rated with.
    pub book: String,
    pub effective_from: DateTime<Utc>,
    pub set_by: String,
    pub set_at: DateTime<Utc>,
}

/// A requested plan change.
pub struct PlanChange<'a> {
    pub plan: PlanKind,
    /// Required for enterprise (its custom book); others use their standard book.
    pub book: Option<&'a str>,
    pub set_by: &'a str,
}

impl PlanAssignment {
    /// A change taking effect at the next hour. Enterprise needs a custom
    /// book; the other plans may only use their standard one.
    pub fn change(
        id: Uuid,
        account_id: Uuid,
        change: &PlanChange<'_>,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let book = match (change.plan, change.book.filter(|b| !b.trim().is_empty())) {
            (PlanKind::Enterprise, Some(b)) => book_code(b)?,
            (PlanKind::Enterprise, None) => {
                return Err(invalid("an enterprise plan needs its custom price book"));
            }
            (plan, Some(b)) if b.trim() != plan.standard_book() => {
                return Err(invalid(format!(
                    "the {} plan uses the {} price book",
                    plan.as_str(),
                    plan.standard_book()
                )));
            }
            (plan, _) => plan.standard_book().to_string(),
        };
        Ok(PlanAssignment {
            id,
            account_id,
            plan: change.plan,
            book,
            effective_from: next_hour(now),
            set_by: change.set_by.to_string(),
            set_at: now,
        })
    }

    /// The plan an account has before any change was recorded: trial while
    /// the account is in trial, pay-as-you-go otherwise, since its creation.
    pub fn implied(account_id: Uuid, in_trial: bool, created_at: DateTime<Utc>) -> Self {
        let plan = if in_trial {
            PlanKind::Trial
        } else {
            PlanKind::PayAsYouGo
        };
        PlanAssignment {
            id: Uuid::nil(),
            account_id,
            plan,
            book: plan.standard_book().to_string(),
            effective_from: created_at,
            set_by: "system".into(),
            set_at: created_at,
        }
    }
}

/// The plan in force at `at`: the latest entry that started at or before
/// it, else `implied`.
pub fn plan_at<'a>(
    history: &'a [PlanAssignment],
    implied: &'a PlanAssignment,
    at: DateTime<Utc>,
) -> &'a PlanAssignment {
    history
        .iter()
        .filter(|p| p.effective_from <= at)
        .max_by_key(|p| (p.effective_from, p.set_at))
        .unwrap_or(implied)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn changes_take_effect_at_the_next_hour() {
        let now = t("2026-12-12T10:15:00Z");
        let a = Uuid::from_u128(1);
        let change = PlanChange {
            plan: PlanKind::Committed,
            book: None,
            set_by: "bill",
        };
        let p = PlanAssignment::change(Uuid::from_u128(2), a, &change, now).unwrap();
        assert_eq!(p.effective_from, t("2026-12-12T11:00:00Z"));
        assert_eq!(p.book, "committed");
        let implied = PlanAssignment::implied(a, false, t("2026-01-01T00:00:00Z"));
        let history = vec![p];
        assert_eq!(plan_at(&history, &implied, now).plan, PlanKind::PayAsYouGo);
        assert_eq!(
            plan_at(&history, &implied, t("2026-12-12T11:00:00Z")).plan,
            PlanKind::Committed
        );
    }

    #[test]
    fn enterprise_needs_a_custom_book_and_others_their_own() {
        let now = t("2026-12-12T10:00:00Z");
        let id = Uuid::from_u128(1);
        let ent = |book| PlanChange {
            plan: PlanKind::Enterprise,
            book,
            set_by: "bill",
        };
        assert!(PlanAssignment::change(id, id, &ent(None), now).is_err());
        let p = PlanAssignment::change(id, id, &ent(Some("acme-2027")), now).unwrap();
        assert_eq!(p.book, "acme-2027");
        let payg = PlanChange {
            plan: PlanKind::PayAsYouGo,
            book: Some("acme-2027"),
            set_by: "bill",
        };
        assert!(PlanAssignment::change(id, id, &payg, now).is_err());
        assert!(book_code("Bad Code").is_err());
    }
}
