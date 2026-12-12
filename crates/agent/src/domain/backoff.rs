//! Reconnect backoff for the agent stream: exponential and capped. A
//! refusal of this agent's identity (not registered, revoked) backs off on
//! its own, slower schedule; both reset only after a session that stayed up
//! for a while, so a control plane that welcomes and then drops or refuses
//! the agent never makes it redial in a tight loop.

use std::time::Duration;

/// A welcomed session that lasted this long counts as healthy.
pub const STABLE_SESSION: Duration = Duration::from_secs(30);

/// How a stream session ended, as far as redialing cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEnd {
    /// Transport trouble, or the control plane closed the stream. `stable`
    /// when the session was welcomed and lasted `STABLE_SESSION`.
    Dropped { stable: bool },
    /// The control plane refused this agent's identity: not registered,
    /// revoked, or its data plane may not connect (gRPC PERMISSION_DENIED
    /// or UNAUTHENTICATED).
    Refused { stable: bool },
    /// Another stream already holds this identity (gRPC ALREADY_EXISTS),
    /// e.g. our own previous stream the control plane has not seen die yet.
    Duplicate,
}

/// The redial schedule of one agent.
#[derive(Clone, Debug, PartialEq)]
pub struct Redial {
    transport: Backoff,
    refused: Backoff,
}

impl Default for Redial {
    fn default() -> Self {
        Self::new()
    }
}

impl Redial {
    /// Transport: 0.5 s doubling to 30 s. Refused: 5 s doubling to 5 min.
    pub fn new() -> Self {
        Self {
            transport: Backoff::new(Duration::from_millis(500), Duration::from_secs(30)),
            refused: Backoff::new(Duration::from_secs(5), Duration::from_secs(300)),
        }
    }

    /// The wait before the next dial after a session ended this way.
    pub fn delay_after(&mut self, end: SessionEnd) -> Duration {
        match end {
            SessionEnd::Dropped { stable } => {
                if stable {
                    self.reset();
                }
                self.transport.next_delay()
            }
            SessionEnd::Refused { stable } => {
                if stable {
                    self.reset();
                }
                self.refused.next_delay()
            }
            SessionEnd::Duplicate => self.transport.next_delay(),
        }
    }

    fn reset(&mut self) {
        self.transport.reset();
        self.refused.reset();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Backoff {
    base: Duration,
    cap: Duration,
    failures: u32,
}

impl Backoff {
    pub fn new(base: Duration, cap: Duration) -> Self {
        Self {
            base,
            cap,
            failures: 0,
        }
    }

    /// The delay before the next attempt; each call doubles it up to the cap.
    pub fn next_delay(&mut self) -> Duration {
        let factor = 1u32.checked_shl(self.failures).unwrap_or(u32::MAX);
        self.failures = self.failures.saturating_add(1);
        self.base.saturating_mul(factor).min(self.cap)
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_until_capped_and_resets() {
        let mut b = Backoff::new(Duration::from_millis(100), Duration::from_millis(350));
        assert_eq!(b.next_delay(), Duration::from_millis(100));
        assert_eq!(b.next_delay(), Duration::from_millis(200));
        assert_eq!(b.next_delay(), Duration::from_millis(350));
        assert_eq!(b.next_delay(), Duration::from_millis(350));
        b.reset();
        assert_eq!(b.next_delay(), Duration::from_millis(100));
    }

    #[test]
    fn refusals_back_off_slowly_and_never_hot_loop() {
        let mut r = Redial::new();
        let refused = SessionEnd::Refused { stable: false };
        let delays: Vec<Duration> = (0..8).map(|_| r.delay_after(refused)).collect();
        assert_eq!(delays[0], Duration::from_secs(5));
        assert_eq!(delays[1], Duration::from_secs(10));
        assert_eq!(
            delays[7],
            Duration::from_secs(300),
            "capped at five minutes"
        );
        // A short welcomed session in between resets nothing.
        r.delay_after(SessionEnd::Dropped { stable: false });
        assert_eq!(r.delay_after(refused), Duration::from_secs(300));
        // A healthy session resets both schedules.
        assert_eq!(
            r.delay_after(SessionEnd::Refused { stable: true }),
            Duration::from_secs(5)
        );
    }

    #[test]
    fn drops_and_duplicates_share_the_transport_schedule() {
        let mut r = Redial::new();
        assert_eq!(
            r.delay_after(SessionEnd::Duplicate),
            Duration::from_millis(500)
        );
        assert_eq!(
            r.delay_after(SessionEnd::Dropped { stable: false }),
            Duration::from_secs(1)
        );
        assert_eq!(
            r.delay_after(SessionEnd::Dropped { stable: true }),
            Duration::from_millis(500)
        );
    }
}
