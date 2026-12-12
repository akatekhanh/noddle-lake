//! Per-account backoff of the background outbox relay.
//!
//! A failed flush waits BASE, then twice as long after every further
//! failure, at most CAP, before the background relay tries that account
//! again; a success (background or a request's own flush) clears it. Only
//! the attempts that double the count log a warning (1, 2, 4, 8, ...), so a
//! stuck account costs a log line every few hours, not every 2 s.
//!
//! An account without an authorization store cannot take any write until
//! one is provisioned; after DEAD_AFTER failed attempts for that reason its
//! pending entries are dead-lettered (outbox.rs). Any other failure (an
//! OpenFGA outage, a configuration error) is never dead-lettered: dropping
//! a tuple delete would keep a revoked grant alive, so those keep retrying
//! at CAP.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use uuid::Uuid;

/// The first retry delay (the relay's own tick).
pub(super) const BASE: Duration = Duration::from_secs(2);
/// The longest delay between two attempts.
pub(super) const CAP: Duration = Duration::from_secs(300);
/// Failed attempts of an account without a store before its pending
/// entries are dead-lettered (about 4 minutes of backoff in all).
pub(super) const DEAD_AFTER: u32 = 8;

/// The delay after `failures` consecutive failures (failures >= 1).
pub(super) fn delay(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    BASE.saturating_mul(1 << doublings).min(CAP)
}

/// Whether the `failures`-th failure gets a warning (powers of two).
pub(super) fn worth_a_warning(failures: u32) -> bool {
    failures.is_power_of_two()
}

#[derive(Clone, Copy, Debug)]
struct State {
    failures: u32,
    next_at: Instant,
}

/// Retry state of every account the background relay saw fail.
#[derive(Default)]
pub(super) struct Retries {
    accounts: Mutex<HashMap<Uuid, State>>,
}

impl Retries {
    /// Whether the background relay should try `account` at `now`.
    pub(super) fn due(&self, account: Uuid, now: Instant) -> bool {
        self.accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&account)
            .is_none_or(|s| s.next_at <= now)
    }

    /// Record a failed attempt; returns the consecutive failures and the
    /// delay before the next attempt.
    pub(super) fn failed(&self, account: Uuid, now: Instant) -> (u32, Duration) {
        let mut accounts = self.accounts.lock().unwrap_or_else(PoisonError::into_inner);
        let failures = accounts.get(&account).map_or(0, |s| s.failures) + 1;
        let wait = delay(failures);
        accounts.insert(
            account,
            State {
                failures,
                next_at: now + wait,
            },
        );
        (failures, wait)
    }

    /// The account flushed: back to the relay's normal pace.
    pub(super) fn succeeded(&self, account: Uuid) {
        self.accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&account);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_double_up_to_the_cap() {
        assert_eq!(delay(1), BASE);
        assert_eq!(delay(2), BASE * 2);
        assert_eq!(delay(4), BASE * 8);
        assert_eq!(delay(9), CAP);
        assert_eq!(delay(u32::MAX), CAP);
        let total: Duration = (1..DEAD_AFTER).map(delay).sum();
        assert!(total > Duration::from_secs(240) && total < Duration::from_secs(900));
    }

    #[test]
    fn only_doubling_attempts_warn() {
        let warned: Vec<u32> = (1..=40).filter(|f| worth_a_warning(*f)).collect();
        assert_eq!(warned, vec![1, 2, 4, 8, 16, 32]);
    }

    #[test]
    fn a_failing_account_waits_and_a_success_clears_it() {
        let r = Retries::default();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let t0 = Instant::now();
        assert!(r.due(a, t0));
        assert_eq!(r.failed(a, t0), (1, BASE));
        assert!(!r.due(a, t0 + BASE / 2));
        assert!(r.due(a, t0 + BASE));
        assert!(r.due(b, t0), "other accounts are not held back");
        assert_eq!(r.failed(a, t0 + BASE), (2, BASE * 2));
        r.succeeded(a);
        assert!(r.due(a, t0 + BASE));
        assert_eq!(r.failed(a, t0).0, 1);
    }
}
