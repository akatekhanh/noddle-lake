//! Token buckets for rate limits (calls or tokens per minute). Time is
//! passed in (epoch ms) so the rules stay pure. A bucket refills
//! continuously at capacity per minute; token usage is known only after a
//! call, so it is debited afterwards and may leave the bucket in debt, which
//! refuses calls until it refills.

/// The renewal period of every limit (openapi RateLimit.renewal_period).
pub const PERIOD_MS: f64 = 60_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Bucket {
    capacity: f64,
    level: f64,
    updated_ms: i64,
}

impl Bucket {
    /// A full bucket of `capacity` units per minute.
    pub fn new(capacity: u32, now_ms: i64) -> Self {
        Self {
            capacity: f64::from(capacity),
            level: f64::from(capacity),
            updated_ms: now_ms,
        }
    }

    pub fn capacity(&self) -> f64 {
        self.capacity
    }

    fn refill(&mut self, now_ms: i64) {
        let elapsed = (now_ms - self.updated_ms).max(0) as f64;
        self.level = (self.level + elapsed * self.capacity / PERIOD_MS).min(self.capacity);
        self.updated_ms = now_ms.max(self.updated_ms);
    }

    /// Whether `n` units are available now (nothing is taken).
    pub fn can_take(&mut self, n: u32, now_ms: i64) -> bool {
        self.refill(now_ms);
        self.level + 1e-9 >= f64::from(n)
    }

    /// Take `n` units when available; false leaves the bucket unchanged.
    pub fn try_take(&mut self, n: u32, now_ms: i64) -> bool {
        self.refill(now_ms);
        let n = f64::from(n);
        if self.level + 1e-9 < n {
            return false;
        }
        self.level -= n;
        true
    }

    /// Whether anything is left (a token bucket in debt refuses calls).
    pub fn has_room(&mut self, now_ms: i64) -> bool {
        self.refill(now_ms);
        self.level > 0.0
    }

    /// Milliseconds until `need` units are available (0 when they are).
    pub fn wait_ms(&mut self, need: f64, now_ms: i64) -> u64 {
        self.refill(now_ms);
        let missing = need - self.level;
        if missing <= 1e-9 || self.capacity <= 0.0 {
            return 0;
        }
        (missing * PERIOD_MS / self.capacity).ceil() as u64
    }

    /// Debit `n` units used, possibly into debt.
    pub fn debit(&mut self, n: u64, now_ms: i64) {
        self.refill(now_ms);
        self.level -= n as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_until_empty_then_refills_over_the_minute() {
        let mut b = Bucket::new(2, 0);
        assert!(b.try_take(1, 0));
        assert!(b.try_take(1, 10));
        assert!(!b.try_take(1, 20), "third call in the same instant");
        assert!(!b.try_take(1, 29_000), "half a call refilled");
        assert!(
            b.try_take(1, 30_000),
            "one call refilled after half a minute"
        );
        assert!(b.try_take(1, 600_000) && b.try_take(1, 600_000));
        assert!(!b.try_take(1, 600_000), "never above capacity");
    }

    #[test]
    fn token_debt_refuses_until_repaid() {
        let mut b = Bucket::new(100, 0);
        assert!(b.has_room(0));
        b.debit(250, 0);
        assert!(!b.has_room(0));
        assert!(!b.has_room(60_000), "150 in debt, 100 refilled");
        assert!(b.has_room(91_000));
    }

    #[test]
    fn waits_are_what_the_refill_needs() {
        let mut b = Bucket::new(60, 0);
        assert_eq!(b.wait_ms(1.0, 0), 0);
        b.debit(60, 0);
        assert_eq!(b.wait_ms(1.0, 0), 1_000, "one call a second");
        b.debit(30, 0);
        assert_eq!(b.wait_ms(1.0, 0), 31_000, "debt is repaid first");
    }

    #[test]
    fn time_going_backwards_does_not_refill() {
        let mut b = Bucket::new(1, 1_000);
        assert!(b.try_take(1, 1_000));
        assert!(!b.try_take(1, 0));
    }
}
