//! Audit-log helpers (business-spec audit). A test tags each call it makes
//! with a User-Agent of its own, so its events can be told apart from every
//! other caller's - also the unauthenticated ones, which name no principal.

use super::{Stack, unique};
use crate::clients::audit::ACCOUNT_EVENTS;
use crate::clients::metastore::Api;
use anyhow::{Result, bail};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Now, in epoch ms (the unit of AuditEvent.event_time).
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// How long a call's event may take to show up: the event is written after
/// the handler returns (R-13).
const SETTLE: Duration = Duration::from_secs(15);

/// One test's tagged calls.
pub struct Tagged {
    /// The User-Agent every tagged call sends.
    pub ua: String,
    /// When the test started, minus a margin: the lower bound of its events.
    pub since: i64,
    sent: AtomicUsize,
}

impl Default for Tagged {
    fn default() -> Self {
        Self::new()
    }
}

impl Tagged {
    pub fn new() -> Self {
        Self {
            ua: unique("e2e-audit-ua"),
            since: now_ms() - 2_000,
            sent: AtomicUsize::new(0),
        }
    }

    /// A call through `api` carrying this test's User-Agent.
    pub async fn call(
        &self,
        api: &Api,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value)> {
        self.sent.fetch_add(1, Ordering::SeqCst);
        api.call(method, path, body, &[("User-Agent", &self.ua)])
            .await
    }

    /// Tagged calls made so far.
    pub fn sent(&self) -> usize {
        self.sent.load(Ordering::SeqCst)
    }

    /// The account's events since `since` that carry this tag, newest
    /// first, as the account admin.
    pub async fn events(&self, stack: &Stack) -> Result<Vec<Value>> {
        let filters = [("start_time", self.since.to_string())];
        let all = stack
            .account_admin()
            .all_audit_events(ACCOUNT_EVENTS, &filters)
            .await?;
        Ok(all
            .into_iter()
            .filter(|e| e["user_agent"].as_str() == Some(self.ua.as_str()))
            .collect())
    }

    /// The tagged events once there is at least one per tagged call (and a
    /// moment more, so an extra event would show too).
    pub async fn settled(&self, stack: &Stack) -> Result<Vec<Value>> {
        let deadline = Instant::now() + SETTLE;
        loop {
            let events = self.events(stack).await?;
            if events.len() >= self.sent() {
                tokio::time::sleep(Duration::from_millis(500)).await;
                return self.events(stack).await;
            }
            if Instant::now() > deadline {
                bail!(
                    "{} tagged calls but {} events after {SETTLE:?}: {events:#?}",
                    self.sent(),
                    events.len()
                );
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// The events whose `key` equals `value`.
pub fn having<'a>(events: &'a [Value], key: &str, value: &Value) -> Vec<&'a Value> {
    events.iter().filter(|e| &e[key] == value).collect()
}

/// The single event of `events` matching `pred`; fails on none or several.
pub fn only<'a>(
    events: &'a [Value],
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Result<&'a Value> {
    let found: Vec<&Value> = events.iter().filter(|e| pred(e)).collect();
    match found.as_slice() {
        [one] => Ok(one),
        _ => bail!(
            "expected exactly one event for {what}, got {}: {found:#?}",
            found.len()
        ),
    }
}

/// The `event_id`s of `events`, in order.
pub fn ids(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| e["event_id"].as_str().map(String::from))
        .collect()
}
