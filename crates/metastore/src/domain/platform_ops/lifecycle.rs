//! Account closure (platform_operations.lifecycle): an account admin
//! requests it, a PLATFORM_ADMIN confirms it; the account is then closing -
//! read-only for a 30-day export window - and deleted afterwards by the
//! account purge (purge.rs, ADR-039), which marks the closure deleted once
//! its report is verified.

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

/// Days a closing account stays readable for export.
pub const EXPORT_WINDOW_DAYS: i64 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosureState {
    Requested,
    Confirmed,
    Withdrawn,
    Cancelled,
    Deleted,
}

impl ClosureState {
    pub const ALL: [ClosureState; 5] = [
        ClosureState::Requested,
        ClosureState::Confirmed,
        ClosureState::Withdrawn,
        ClosureState::Cancelled,
        ClosureState::Deleted,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ClosureState::Requested => "requested",
            ClosureState::Confirmed => "confirmed",
            ClosureState::Withdrawn => "withdrawn",
            ClosureState::Cancelled => "cancelled",
            ClosureState::Deleted => "deleted",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        ClosureState::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| invalid(format!("{raw:?} is not a closure state")))
    }

    /// Whether a new request may replace a closure in this state.
    fn is_settled_open(self) -> bool {
        matches!(self, ClosureState::Withdrawn | ClosureState::Cancelled)
    }
}

/// The account's closure record (one per account, reused by a new request).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closure {
    pub account_id: Uuid,
    pub state: ClosureState,
    pub reason: String,
    pub requested_by: String,
    pub requested_at: DateTime<Utc>,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub export_ends_at: Option<DateTime<Utc>>,
    pub deleted_at: Option<DateTime<Utc>>,
    /// `stub_recorded` for closures the phase-11 stub deleted; the purge
    /// keeps its progress in its own run (purge::PurgeRun) and leaves this
    /// empty.
    pub purge_state: Option<String>,
    pub updated_at: DateTime<Utc>,
}

fn illegal(action: &str, from: ClosureState) -> DomainError {
    invalid(format!(
        "cannot {action} a closure that is {}",
        from.as_str()
    ))
}

impl Closure {
    /// A new request, replacing a withdrawn or cancelled one.
    pub fn request(
        previous: Option<&Closure>,
        account_id: Uuid,
        by: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if let Some(p) = previous.filter(|p| !p.state.is_settled_open()) {
            return Err(illegal("request again", p.state));
        }
        Ok(Closure {
            account_id,
            state: ClosureState::Requested,
            reason: bounded_text("reason", reason, 0, 500)?,
            requested_by: by.to_string(),
            requested_at: now,
            confirmed_by: None,
            confirmed_at: None,
            export_ends_at: None,
            deleted_at: None,
            purge_state: None,
            updated_at: now,
        })
    }

    /// The account admin takes the request back before it is confirmed.
    pub fn withdraw(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.state != ClosureState::Requested {
            return Err(illegal("withdraw", self.state));
        }
        self.state = ClosureState::Withdrawn;
        self.updated_at = now;
        Ok(())
    }

    /// A PLATFORM_ADMIN confirms: the export window starts now.
    pub fn confirm(&mut self, by: &str, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.state != ClosureState::Requested {
            return Err(illegal("confirm", self.state));
        }
        self.state = ClosureState::Confirmed;
        self.confirmed_by = Some(by.to_string());
        self.confirmed_at = Some(now);
        self.export_ends_at = Some(now + Duration::days(EXPORT_WINDOW_DAYS));
        self.updated_at = now;
        Ok(())
    }

    /// A PLATFORM_ADMIN cancels a request or a closure within its window.
    pub fn cancel(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if !matches!(
            self.state,
            ClosureState::Requested | ClosureState::Confirmed
        ) {
            return Err(illegal("cancel", self.state));
        }
        self.state = ClosureState::Cancelled;
        self.updated_at = now;
        Ok(())
    }

    /// Whether the export window is over and the account is to be deleted.
    pub fn due(&self, now: DateTime<Utc>) -> bool {
        self.state == ClosureState::Confirmed && self.export_ends_at.is_some_and(|e| e <= now)
    }

    /// Deleted: the account purge finished and was verified.
    pub fn mark_purged(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if !self.due(now) {
            return Err(illegal("delete", self.state));
        }
        self.state = ClosureState::Deleted;
        self.deleted_at = Some(now);
        self.purge_state = None;
        self.updated_at = now;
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
    fn closure_runs_request_confirm_window_delete() {
        let id = Uuid::from_u128(1);
        let mut c = Closure::request(None, id, "alice", "moving", now()).unwrap();
        assert!(Closure::request(Some(&c), id, "alice", "", now()).is_err());
        assert!(c.mark_purged(now()).is_err());
        c.confirm("root", now()).unwrap();
        assert!(!c.due(now() + Duration::days(29)));
        assert!(c.due(now() + Duration::days(30)));
        c.mark_purged(now() + Duration::days(30)).unwrap();
        assert_eq!(c.state, ClosureState::Deleted);
        assert_eq!(c.purge_state, None);
        assert!(c.cancel(now()).is_err());
    }

    #[test]
    fn a_withdrawn_request_can_be_made_again() {
        let id = Uuid::from_u128(1);
        let mut c = Closure::request(None, id, "alice", "", now()).unwrap();
        c.withdraw(now()).unwrap();
        assert!(Closure::request(Some(&c), id, "alice", "again", now()).is_ok());
    }
}
