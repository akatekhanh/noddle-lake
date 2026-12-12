//! The endpoints' rate limits, kept in this gateway's memory: one bucket per
//! endpoint (or endpoint and principal) and per counted unit. A call is
//! admitted only when every limit has room, then takes one call from each;
//! tokens are debited after the call, from what the provider reported.

use std::collections::HashMap;
use std::sync::Mutex;

use uuid::Uuid;

use crate::domain::config::{LimitKey, RateLimit};
use crate::domain::limit::Bucket;

/// The message of a refused call.
pub const LIMITED: &str =
    "RESOURCE_EXHAUSTED: the serving endpoint's rate limit is reached; retry later.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Unit {
    Calls,
    Tokens,
}

type BucketId = (Uuid, Option<String>, Unit);

/// Buckets of every endpoint this gateway served.
#[derive(Default)]
pub struct Limiter {
    buckets: Mutex<HashMap<BucketId, Bucket>>,
}

fn id(endpoint: Uuid, principal: &str, limit: &RateLimit, unit: Unit) -> BucketId {
    let who = (limit.key == LimitKey::Principal).then(|| principal.to_string());
    (endpoint, who, unit)
}

/// The bucket of `id`, recreated when the configured capacity changed.
fn bucket(
    map: &mut HashMap<BucketId, Bucket>,
    id: BucketId,
    capacity: u32,
    now_ms: i64,
) -> &mut Bucket {
    let fresh = map
        .get(&id)
        .is_none_or(|b| b.capacity() != f64::from(capacity));
    if fresh {
        map.insert(id.clone(), Bucket::new(capacity, now_ms));
    }
    map.entry(id)
        .or_insert_with(|| Bucket::new(capacity, now_ms))
}

impl Limiter {
    /// Admit one call of `principal` on `endpoint`, or refuse it whole.
    pub fn admit(
        &self,
        endpoint: Uuid,
        principal: &str,
        limits: &[RateLimit],
        now_ms: i64,
    ) -> bool {
        let Ok(mut map) = self.buckets.lock() else {
            return false;
        };
        for l in limits {
            if let Some(c) = l.calls
                && !bucket(&mut map, id(endpoint, principal, l, Unit::Calls), c, now_ms)
                    .can_take(1, now_ms)
            {
                return false;
            }
            if let Some(t) = l.tokens
                && !bucket(
                    &mut map,
                    id(endpoint, principal, l, Unit::Tokens),
                    t,
                    now_ms,
                )
                .has_room(now_ms)
            {
                return false;
            }
        }
        for l in limits {
            if let Some(c) = l.calls {
                bucket(&mut map, id(endpoint, principal, l, Unit::Calls), c, now_ms)
                    .try_take(1, now_ms);
            }
        }
        true
    }

    /// Debit the tokens a call used.
    pub fn debit(
        &self,
        (endpoint, principal): (Uuid, &str),
        limits: &[RateLimit],
        tokens: u64,
        now_ms: i64,
    ) {
        let Ok(mut map) = self.buckets.lock() else {
            return;
        };
        for l in limits {
            if let Some(t) = l.tokens {
                bucket(
                    &mut map,
                    id(endpoint, principal, l, Unit::Tokens),
                    t,
                    now_ms,
                )
                .debit(tokens, now_ms);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(key: LimitKey, calls: Option<u32>, tokens: Option<u32>) -> RateLimit {
        RateLimit { key, calls, tokens }
    }

    #[test]
    fn per_principal_and_per_endpoint_calls() {
        let l = Limiter::default();
        let e = Uuid::new_v4();
        let limits = [
            limit(LimitKey::Principal, Some(1), None),
            limit(LimitKey::Endpoint, Some(2), None),
        ];
        assert!(l.admit(e, "ann", &limits, 0));
        assert!(!l.admit(e, "ann", &limits, 0), "ann's own limit");
        assert!(l.admit(e, "bob", &limits, 0));
        assert!(!l.admit(e, "cy", &limits, 0), "the endpoint's limit");
        assert!(
            l.admit(Uuid::new_v4(), "ann", &limits, 0),
            "another endpoint"
        );
    }

    #[test]
    fn a_refused_call_takes_nothing() {
        let l = Limiter::default();
        let e = Uuid::new_v4();
        let limits = [
            limit(LimitKey::Endpoint, Some(5), None),
            limit(LimitKey::Principal, Some(1), None),
        ];
        assert!(l.admit(e, "ann", &limits, 0));
        for _ in 0..3 {
            assert!(!l.admit(e, "ann", &limits, 0));
        }
        for who in ["b", "c", "d", "e"] {
            assert!(
                l.admit(e, who, &limits, 0),
                "{who}: endpoint bucket untouched"
            );
        }
    }

    #[test]
    fn tokens_are_debited_after_the_call() {
        let l = Limiter::default();
        let e = Uuid::new_v4();
        let limits = [limit(LimitKey::Endpoint, None, Some(100))];
        assert!(l.admit(e, "ann", &limits, 0));
        l.debit((e, "ann"), &limits, 150, 0);
        assert!(!l.admit(e, "ann", &limits, 0));
        assert!(l.admit(e, "ann", &limits, 60_000));
    }
}
