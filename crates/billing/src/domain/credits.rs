//! Credits and commitments (platform_operations.pricing): credits - trial,
//! commitment, promotion, or the balance of a credit note on a paid
//! invoice - apply before anything is billed, oldest expiry first. A
//! prepaid commitment is a credit drawn down by usage; a minimum commitment
//! bills its shortfall when its term ends.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CreditKind {
    Trial,
    Commitment,
    Promotion,
    CreditNote,
}

impl CreditKind {
    pub const ALL: [CreditKind; 4] = [
        CreditKind::Trial,
        CreditKind::Commitment,
        CreditKind::Promotion,
        CreditKind::CreditNote,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CreditKind::Trial => "trial",
            CreditKind::Commitment => "commitment",
            CreditKind::Promotion => "promotion",
            CreditKind::CreditNote => "credit_note",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        CreditKind::ALL
            .into_iter()
            .find(|k| k.as_str() == raw.trim())
            .ok_or_else(|| invalid(format!("{raw:?} is not a credit kind")))
    }
}

/// A credit grant and what is left of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credit {
    pub id: Uuid,
    pub account_id: Uuid,
    pub kind: CreditKind,
    pub amount_micros: i64,
    pub remaining_micros: i64,
    pub starts_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub reason: String,
    pub granted_by: String,
    pub granted_at: DateTime<Utc>,
    pub commitment_id: Option<Uuid>,
}

/// A requested grant (grantCredit: trial or promotion; the other kinds
/// come from commitments and credit notes).
pub struct CreditGrant<'a> {
    pub kind: &'a str,
    pub amount_micros: i64,
    pub starts_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub reason: &'a str,
}

impl Credit {
    /// A credit as staff grant it.
    pub fn grant(
        (id, account_id): (Uuid, Uuid),
        grant: &CreditGrant<'_>,
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let kind = CreditKind::parse(grant.kind)?;
        if !matches!(kind, CreditKind::Trial | CreditKind::Promotion) {
            return Err(invalid(
                "staff grant trial or promotion credits; commitments and credit notes make their own",
            ));
        }
        if grant.amount_micros <= 0 {
            return Err(invalid("a credit amount must be positive"));
        }
        if grant.expires_at <= grant.starts_at || grant.expires_at <= now {
            return Err(invalid(
                "a credit must expire after it starts and in the future",
            ));
        }
        Ok(Credit {
            id,
            account_id,
            kind,
            amount_micros: grant.amount_micros,
            remaining_micros: grant.amount_micros,
            starts_at: grant.starts_at,
            expires_at: grant.expires_at,
            reason: bounded_text("reason", grant.reason, 1, 500)?,
            granted_by: by.to_string(),
            granted_at: now,
            commitment_id: None,
        })
    }

    /// Whether it can pay for usage of `[start, end)`.
    pub fn usable_for(&self, (start, end): (DateTime<Utc>, DateTime<Utc>)) -> bool {
        self.remaining_micros > 0 && self.starts_at < end && self.expires_at > start
    }
}

/// One draw on a credit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    pub credit_id: Uuid,
    pub amount_micros: i64,
}

/// Draws covering up to `due` from the credits usable for `period`,
/// oldest expiry first (then oldest grant).
pub fn draw(credits: &[Credit], due: i64, period: (DateTime<Utc>, DateTime<Utc>)) -> Vec<Draw> {
    let mut usable: Vec<&Credit> = credits.iter().filter(|c| c.usable_for(period)).collect();
    usable.sort_by_key(|c| (c.expires_at, c.granted_at, c.id));
    let mut left = due.max(0);
    let mut out = Vec::new();
    for c in usable {
        if left == 0 {
            break;
        }
        let take = c.remaining_micros.min(left);
        out.push(Draw {
            credit_id: c.id,
            amount_micros: take,
        });
        left -= take;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitmentKind {
    /// Paid up front, drawn down by usage (a commitment credit).
    Prepaid,
    /// Billed at the end of its term for whatever usage did not reach.
    Minimum,
}

impl CommitmentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CommitmentKind::Prepaid => "prepaid",
            CommitmentKind::Minimum => "minimum",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw.trim() {
            "prepaid" => Ok(CommitmentKind::Prepaid),
            "minimum" => Ok(CommitmentKind::Minimum),
            other => Err(invalid(format!(
                "commitment kind must be prepaid or minimum (got {other:?})"
            ))),
        }
    }
}

/// A commitment of an account (committed plans; byoc's annual minimum).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commitment {
    pub id: Uuid,
    pub account_id: Uuid,
    pub kind: CommitmentKind,
    pub amount_micros: i64,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    /// The invoice that settled a minimum commitment's shortfall.
    pub settled_invoice_id: Option<Uuid>,
}

impl Commitment {
    pub fn new(
        (id, account_id): (Uuid, Uuid),
        (kind, amount_micros): (CommitmentKind, i64),
        (starts_at, ends_at): (DateTime<Utc>, DateTime<Utc>),
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if amount_micros <= 0 {
            return Err(invalid("a commitment amount must be positive"));
        }
        if ends_at <= starts_at || ends_at <= now {
            return Err(invalid(
                "a commitment must end after it starts and in the future",
            ));
        }
        Ok(Commitment {
            id,
            account_id,
            kind,
            amount_micros,
            starts_at,
            ends_at,
            created_by: by.to_string(),
            created_at: now,
            settled_invoice_id: None,
        })
    }

    /// The credit a prepaid commitment is drawn down from.
    pub fn prepaid_credit(&self, id: Uuid) -> Option<Credit> {
        (self.kind == CommitmentKind::Prepaid).then(|| Credit {
            id,
            account_id: self.account_id,
            kind: CreditKind::Commitment,
            amount_micros: self.amount_micros,
            remaining_micros: self.amount_micros,
            starts_at: self.starts_at,
            expires_at: self.ends_at,
            reason: format!("prepaid commitment {}", self.id),
            granted_by: self.created_by.clone(),
            granted_at: self.created_at,
            commitment_id: Some(self.id),
        })
    }

    /// Whether a minimum commitment's term ends inside `[start, end)` and
    /// its shortfall is not billed yet.
    pub fn due_in(&self, (start, end): (DateTime<Utc>, DateTime<Utc>)) -> bool {
        self.kind == CommitmentKind::Minimum
            && self.settled_invoice_id.is_none()
            && self.ends_at > start
            && self.ends_at <= end
    }

    /// What usage billed in the term did not reach.
    pub fn shortfall(&self, billed_in_term: i64) -> i64 {
        (self.amount_micros - billed_in_term).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn credit(id: u128, remaining: i64, expires: &str) -> Credit {
        Credit {
            id: Uuid::from_u128(id),
            account_id: Uuid::from_u128(1),
            kind: CreditKind::Promotion,
            amount_micros: remaining,
            remaining_micros: remaining,
            starts_at: t("2026-01-01T00:00:00Z"),
            expires_at: t(expires),
            reason: "r".into(),
            granted_by: "bill".into(),
            granted_at: t("2026-01-01T00:00:00Z"),
            commitment_id: None,
        }
    }

    // covers("AC-BILL-02")
    #[test]
    fn credits_apply_oldest_expiry_first() {
        let credits = vec![
            credit(1, 50, "2027-06-01T00:00:00Z"),
            credit(2, 30, "2027-01-15T00:00:00Z"),
            credit(3, 99, "2026-11-30T00:00:00Z"),
        ];
        let period = (t("2026-12-01T00:00:00Z"), t("2027-01-01T00:00:00Z"));
        let draws = draw(&credits, 60, period);
        assert_eq!(
            draws,
            vec![
                Draw {
                    credit_id: Uuid::from_u128(2),
                    amount_micros: 30
                },
                Draw {
                    credit_id: Uuid::from_u128(1),
                    amount_micros: 30
                },
            ],
            "the expired credit is skipped"
        );
        assert!(draw(&credits, 0, period).is_empty());
    }

    #[test]
    fn minimum_commitments_bill_their_shortfall_once() {
        let now = t("2026-01-01T00:00:00Z");
        let ids = (Uuid::from_u128(1), Uuid::from_u128(2));
        let term = (now, t("2027-01-01T00:00:00Z"));
        let c = Commitment::new(ids, (CommitmentKind::Minimum, 100), term, "bill", now).unwrap();
        assert!(c.due_in((t("2026-12-01T00:00:00Z"), t("2027-01-01T00:00:00Z"))));
        assert!(!c.due_in((t("2026-11-01T00:00:00Z"), t("2026-12-01T00:00:00Z"))));
        assert_eq!(c.shortfall(70), 30);
        assert_eq!(c.shortfall(170), 0);
        assert!(c.prepaid_credit(Uuid::from_u128(3)).is_none());
    }
}
