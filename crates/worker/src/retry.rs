//! Retry strategies for job attempts. Pure: given the attempt number and the
//! error, decide whether to try again and after how long.
//!
//! Only Iceberg commit conflicts are retried: the catalog rejected our commit
//! because another writer committed first (ADR-006: optimistic commits).

use crate::runner::JobError;
use std::time::Duration;

pub trait RetryStrategy {
    /// `attempt` is the 1-based number of the attempt that just failed.
    /// Returns the delay before the next attempt, or None to give up.
    fn next_delay(&self, attempt: u32, error: &JobError) -> Option<Duration>;
}

/// Never retries.
pub struct NoRetry;

impl RetryStrategy for NoRetry {
    fn next_delay(&self, _: u32, _: &JobError) -> Option<Duration> {
        None
    }
}

/// Retries commit conflicts up to `max_attempts` in total, with exponential
/// backoff from `base` (base, 2*base, 4*base, ... capped at `cap`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoundedBackoff {
    pub max_attempts: u32,
    pub base: Duration,
    pub cap: Duration,
}

impl BoundedBackoff {
    pub fn new(max_attempts: u32, base: Duration) -> Self {
        Self {
            max_attempts,
            base,
            cap: Duration::from_secs(10),
        }
    }
}

impl RetryStrategy for BoundedBackoff {
    fn next_delay(&self, attempt: u32, error: &JobError) -> Option<Duration> {
        if !error.is_retryable() || attempt >= self.max_attempts {
            return None;
        }
        let factor = 1u32
            .checked_shl(attempt.saturating_sub(1))
            .unwrap_or(u32::MAX);
        Some(self.base.saturating_mul(factor).min(self.cap))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conflict() -> JobError {
        JobError::CommitConflict("409".into())
    }

    #[test]
    fn retries_conflicts_with_backoff_until_bounded() {
        let s = BoundedBackoff::new(4, Duration::from_millis(100));
        assert_eq!(
            s.next_delay(1, &conflict()),
            Some(Duration::from_millis(100))
        );
        assert_eq!(
            s.next_delay(2, &conflict()),
            Some(Duration::from_millis(200))
        );
        assert_eq!(
            s.next_delay(3, &conflict()),
            Some(Duration::from_millis(400))
        );
        assert_eq!(s.next_delay(4, &conflict()), None);
    }

    #[test]
    fn never_retries_other_errors() {
        let s = BoundedBackoff::new(5, Duration::from_millis(1));
        assert_eq!(s.next_delay(1, &JobError::Failed("syntax".into())), None);
        assert_eq!(NoRetry.next_delay(1, &conflict()), None);
    }

    #[test]
    fn backoff_is_capped() {
        let s = BoundedBackoff {
            max_attempts: 100,
            base: Duration::from_secs(1),
            cap: Duration::from_secs(3),
        };
        assert_eq!(s.next_delay(40, &conflict()), Some(Duration::from_secs(3)));
    }
}
