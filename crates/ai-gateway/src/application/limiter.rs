//! The endpoints' rate limits, kept in this gateway's memory (phase 13):
//! one bucket per endpoint, per caller, per named user or service principal
//! and per named group, for calls and for tokens. A named user or service
//! limit replaces the caller's `principal` bucket; a group limit applies to
//! every member, sharing one bucket. A call is admitted only when every
//! limit that applies has room, then takes one call from each; tokens are
//! debited after the call, from what the provider reported. A refused call
//! takes nothing and learns how long until every full bucket has room.

use std::collections::HashMap;
use std::sync::Mutex;

use uuid::Uuid;

use crate::domain::config::{LimitKey, RateLimit};
use crate::domain::limit::Bucket;

/// The message of a refused call.
pub const LIMITED: &str =
    "RESOURCE_EXHAUSTED: the serving endpoint's rate limit is reached; retry later.";

/// Who is calling: the principal and the groups (of those limits name) it
/// is in.
#[derive(Clone, Copy, Debug)]
pub struct Caller<'a> {
    pub principal: &'a str,
    pub groups: &'a [String],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Unit {
    Calls,
    Tokens,
}

/// Whose bucket a limit fills.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Scope {
    Endpoint,
    Caller(String),
    Named(LimitKey, String),
}

type BucketId = (Uuid, Scope, Unit);

/// Buckets of every endpoint this gateway served.
#[derive(Default)]
pub struct Limiter {
    buckets: Mutex<HashMap<BucketId, Bucket>>,
}

/// The limits that apply to `caller`, with whose bucket each fills.
fn applicable<'l>(limits: &'l [RateLimit], caller: Caller<'_>) -> Vec<(&'l RateLimit, Scope)> {
    fn named(l: &RateLimit) -> Option<&str> {
        l.principal.as_deref().map(str::trim)
    }
    let own = |l: &RateLimit| {
        matches!(l.key, LimitKey::User | LimitKey::ServicePrincipal)
            && named(l) == Some(caller.principal)
    };
    let overridden = limits.iter().any(own);
    let mut out = Vec::new();
    for l in limits {
        let scope = match l.key {
            LimitKey::Endpoint => Scope::Endpoint,
            LimitKey::Principal if overridden => continue,
            LimitKey::Principal => Scope::Caller(caller.principal.to_string()),
            LimitKey::User | LimitKey::ServicePrincipal if own(l) => {
                Scope::Named(l.key, caller.principal.to_string())
            }
            LimitKey::Group => match named(l) {
                Some(g) if caller.groups.iter().any(|m| m == g) => {
                    Scope::Named(LimitKey::Group, g.to_string())
                }
                _ => continue,
            },
            _ => continue,
        };
        out.push((l, scope));
    }
    out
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

/// Whole seconds (at least one) covering `ms`.
fn seconds(ms: u64) -> u64 {
    ms.div_ceil(1_000).max(1)
}

impl Limiter {
    /// Admit one call of `caller` on `endpoint`, or refuse it whole with
    /// the seconds until it would be admitted (Retry-After).
    pub fn admit(
        &self,
        endpoint: Uuid,
        caller: Caller<'_>,
        limits: &[RateLimit],
        now_ms: i64,
    ) -> Result<(), u64> {
        let Ok(mut map) = self.buckets.lock() else {
            return Err(1);
        };
        let applies = applicable(limits, caller);
        let mut wait = 0u64;
        for (l, scope) in &applies {
            if let Some(c) = l.calls {
                let b = bucket(&mut map, (endpoint, scope.clone(), Unit::Calls), c, now_ms);
                wait = wait.max(b.wait_ms(1.0, now_ms));
            }
            if let Some(t) = l.tokens {
                let b = bucket(&mut map, (endpoint, scope.clone(), Unit::Tokens), t, now_ms);
                if !b.has_room(now_ms) {
                    wait = wait.max(b.wait_ms(f64::EPSILON, now_ms).max(1));
                }
            }
        }
        if wait > 0 {
            return Err(seconds(wait));
        }
        for (l, scope) in applies {
            if let Some(c) = l.calls {
                bucket(&mut map, (endpoint, scope, Unit::Calls), c, now_ms).try_take(1, now_ms);
            }
        }
        Ok(())
    }

    /// Debit the tokens a call used from every token limit that applies.
    pub fn debit(
        &self,
        (endpoint, caller): (Uuid, Caller<'_>),
        limits: &[RateLimit],
        tokens: u64,
        now_ms: i64,
    ) {
        let Ok(mut map) = self.buckets.lock() else {
            return;
        };
        for (l, scope) in applicable(limits, caller) {
            if let Some(t) = l.tokens {
                bucket(&mut map, (endpoint, scope, Unit::Tokens), t, now_ms).debit(tokens, now_ms);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(
        key: LimitKey,
        who: Option<&str>,
        calls: Option<u32>,
        tokens: Option<u32>,
    ) -> RateLimit {
        RateLimit {
            key,
            principal: who.map(String::from),
            calls,
            tokens,
        }
    }

    fn caller<'a>(principal: &'a str, groups: &'a [String]) -> Caller<'a> {
        Caller { principal, groups }
    }

    #[test]
    fn per_principal_and_per_endpoint_calls() {
        let l = Limiter::default();
        let e = Uuid::new_v4();
        let limits = [
            limit(LimitKey::Principal, None, Some(1), None),
            limit(LimitKey::Endpoint, None, Some(2), None),
        ];
        assert!(l.admit(e, caller("ann", &[]), &limits, 0).is_ok());
        assert_eq!(
            l.admit(e, caller("ann", &[]), &limits, 0),
            Err(60),
            "ann's own limit"
        );
        assert!(l.admit(e, caller("bob", &[]), &limits, 0).is_ok());
        assert_eq!(
            l.admit(e, caller("cy", &[]), &limits, 0),
            Err(30),
            "the endpoint's limit"
        );
        assert!(
            l.admit(Uuid::new_v4(), caller("ann", &[]), &limits, 0)
                .is_ok()
        );
    }

    // covers("AC-AI13-01")
    #[test]
    fn named_users_groups_and_service_principals() {
        let l = Limiter::default();
        let e = Uuid::new_v4();
        let analysts = vec!["analysts".to_string()];
        let limits = [
            limit(LimitKey::Principal, None, Some(1), None),
            limit(LimitKey::User, Some("ann"), Some(3), None),
            limit(LimitKey::ServicePrincipal, Some("etl-bot"), Some(2), None),
            limit(LimitKey::Group, Some("analysts"), Some(4), None),
        ];
        // ann's own limit (3) replaces the per-caller one (1) and the group's
        // shared bucket counts her calls too.
        for _ in 0..3 {
            assert!(l.admit(e, caller("ann", &analysts), &limits, 0).is_ok());
        }
        assert!(l.admit(e, caller("ann", &analysts), &limits, 0).is_err());
        assert!(
            l.admit(e, caller("bob", &analysts), &limits, 0).is_ok(),
            "one left in the group"
        );
        assert!(
            l.admit(e, caller("cy", &analysts), &limits, 0).is_err(),
            "the group is used up"
        );
        assert!(
            l.admit(e, caller("dee", &[]), &limits, 0).is_ok(),
            "not in the group"
        );
        assert!(
            l.admit(e, caller("dee", &[]), &limits, 0).is_err(),
            "per-caller limit"
        );
        for _ in 0..2 {
            assert!(l.admit(e, caller("etl-bot", &[]), &limits, 0).is_ok());
        }
        assert_eq!(l.admit(e, caller("etl-bot", &[]), &limits, 0), Err(30));
    }

    #[test]
    fn a_refused_call_takes_nothing() {
        let l = Limiter::default();
        let e = Uuid::new_v4();
        let limits = [
            limit(LimitKey::Endpoint, None, Some(5), None),
            limit(LimitKey::Principal, None, Some(1), None),
        ];
        assert!(l.admit(e, caller("ann", &[]), &limits, 0).is_ok());
        for _ in 0..3 {
            assert!(l.admit(e, caller("ann", &[]), &limits, 0).is_err());
        }
        for who in ["b", "c", "d", "e"] {
            assert!(
                l.admit(e, caller(who, &[]), &limits, 0).is_ok(),
                "{who}: endpoint bucket untouched"
            );
        }
    }

    #[test]
    fn tokens_are_debited_after_the_call_and_wait_for_the_debt() {
        let l = Limiter::default();
        let e = Uuid::new_v4();
        let limits = [limit(LimitKey::Endpoint, None, None, Some(100))];
        assert!(l.admit(e, caller("ann", &[]), &limits, 0).is_ok());
        l.debit((e, caller("ann", &[])), &limits, 150, 0);
        assert_eq!(
            l.admit(e, caller("ann", &[]), &limits, 0),
            Err(30),
            "50 in debt"
        );
        assert!(l.admit(e, caller("ann", &[]), &limits, 60_000).is_ok());
    }
}
