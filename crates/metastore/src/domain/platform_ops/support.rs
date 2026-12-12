//! Support access (platform_operations.support_access): a SUPPORT or
//! PLATFORM_ADMIN staff member asks for read-only access to one account
//! with a reason and a duration (at most 72 hours); an account admin
//! approves or denies it. Access exists only while approved and unexpired.

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

/// The longest support access one request may ask for.
pub const MAX_SUPPORT_HOURS: i32 = 72;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportState {
    Pending,
    Approved,
    Denied,
    Revoked,
    Withdrawn,
}

impl SupportState {
    pub const ALL: [SupportState; 5] = [
        SupportState::Pending,
        SupportState::Approved,
        SupportState::Denied,
        SupportState::Revoked,
        SupportState::Withdrawn,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SupportState::Pending => "pending",
            SupportState::Approved => "approved",
            SupportState::Denied => "denied",
            SupportState::Revoked => "revoked",
            SupportState::Withdrawn => "withdrawn",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        SupportState::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| invalid(format!("{raw:?} is not a support access state")))
    }
}

/// One support access request and its decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SupportAccess {
    pub id: Uuid,
    pub account_id: Uuid,
    pub requested_by: String,
    pub reason: String,
    pub duration_hours: i32,
    pub state: SupportState,
    pub requested_at: DateTime<Utc>,
    pub decided_by: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_by: Option<String>,
    pub revoked_at: Option<DateTime<Utc>>,
}

fn illegal(action: &str, from: SupportState) -> DomainError {
    invalid(format!(
        "cannot {action} a support access that is {}",
        from.as_str()
    ))
}

impl SupportAccess {
    /// A new pending request; the reason is required (1-500 characters).
    pub fn request(
        id: Uuid,
        account_id: Uuid,
        by: &str,
        (reason, duration_hours): (&str, i32),
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if !(1..=MAX_SUPPORT_HOURS).contains(&duration_hours) {
            return Err(invalid(format!(
                "duration_hours must be 1 to {MAX_SUPPORT_HOURS}"
            )));
        }
        Ok(SupportAccess {
            id,
            account_id,
            requested_by: by.to_string(),
            reason: bounded_text("reason", reason, 1, 500)?,
            duration_hours,
            state: SupportState::Pending,
            requested_at: now,
            decided_by: None,
            decided_at: None,
            expires_at: None,
            revoked_by: None,
            revoked_at: None,
        })
    }

    /// The state as shown: an approved access past its expiry is `expired`.
    pub fn shown_state(&self, now: DateTime<Utc>) -> &'static str {
        if self.state == SupportState::Approved && !self.is_active(now) {
            return "expired";
        }
        self.state.as_str()
    }

    /// Whether the access is in force at `now`.
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        self.state == SupportState::Approved && self.expires_at.is_some_and(|e| now < e)
    }

    /// An account admin approves: access runs from now for its duration.
    pub fn approve(&mut self, by: &str, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.state != SupportState::Pending {
            return Err(illegal("approve", self.state));
        }
        self.state = SupportState::Approved;
        self.decided_by = Some(by.to_string());
        self.decided_at = Some(now);
        self.expires_at = Some(now + Duration::hours(i64::from(self.duration_hours)));
        Ok(())
    }

    pub fn deny(&mut self, by: &str, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.state != SupportState::Pending {
            return Err(illegal("deny", self.state));
        }
        self.state = SupportState::Denied;
        self.decided_by = Some(by.to_string());
        self.decided_at = Some(now);
        Ok(())
    }

    /// An account admin ends an approved access early.
    pub fn revoke(&mut self, by: &str, now: DateTime<Utc>) -> Result<(), DomainError> {
        if !self.is_active(now) {
            return Err(illegal("revoke", self.state));
        }
        self.state = SupportState::Revoked;
        self.revoked_by = Some(by.to_string());
        self.revoked_at = Some(now);
        Ok(())
    }

    /// The requester withdraws a pending request or ends its own access.
    pub fn withdraw(&mut self, by: &str, now: DateTime<Utc>) -> Result<(), DomainError> {
        let open = self.state == SupportState::Pending || self.is_active(now);
        if !open {
            return Err(illegal("withdraw", self.state));
        }
        self.state = SupportState::Withdrawn;
        self.revoked_by = Some(by.to_string());
        self.revoked_at = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_765_000_000, 0).unwrap()
    }

    #[test]
    fn access_exists_only_between_approval_and_expiry() {
        let id = Uuid::from_u128(1);
        let mut a = SupportAccess::request(id, id, "sam", ("ticket 42", 2), now()).unwrap();
        assert!(!a.is_active(now()));
        a.approve("admin", now()).unwrap();
        assert!(a.is_active(now() + Duration::minutes(119)));
        assert!(!a.is_active(now() + Duration::hours(2)));
        assert_eq!(a.shown_state(now() + Duration::hours(3)), "expired");
        assert!(a.approve("admin", now()).is_err());
        a.revoke("admin", now()).unwrap();
        assert!(!a.is_active(now()));
    }

    #[test]
    fn requests_are_bounded() {
        let id = Uuid::from_u128(1);
        assert!(SupportAccess::request(id, id, "sam", ("x", 73), now()).is_err());
        assert!(SupportAccess::request(id, id, "sam", ("  ", 1), now()).is_err());
        let mut a = SupportAccess::request(id, id, "sam", ("x", 72), now()).unwrap();
        a.deny("admin", now()).unwrap();
        assert!(a.withdraw("sam", now()).is_err());
    }
}
