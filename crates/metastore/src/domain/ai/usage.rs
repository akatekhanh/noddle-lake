//! Serving usage (business-spec ai.ai_gateway: M1 counts only). The AI
//! gateway reports one event per call - who, which endpoint and served
//! entity, token counts, latency and status, never a prompt or an answer -
//! and getServingEndpointUsage folds them into time buckets.

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

/// Widest window one usage request may span (31 days).
pub const MAX_WINDOW_DAYS: i64 = 31;
/// The window when the request names none.
pub const DEFAULT_WINDOW_HOURS: i64 = 24;
const MAX_STATUS_LEN: usize = 32;

/// One gateway call, as reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageEvent {
    /// The gateway's id of the call; a replayed report is recorded once.
    pub request_id: Uuid,
    pub endpoint_id: Uuid,
    pub principal: String,
    pub served_entity: Option<String>,
    pub at: DateTime<Utc>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub latency_ms: i64,
    /// `ok`, or the error code the caller got.
    pub status: String,
}

impl UsageEvent {
    /// Counts are never negative; the status is a short code.
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.input_tokens < 0 || self.output_tokens < 0 || self.latency_ms < 0 {
            return Err(DomainError::Invalid(
                "usage counts and latency are never negative".into(),
            ));
        }
        let plain = self
            .status
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if self.status.is_empty() || self.status.len() > MAX_STATUS_LEN || !plain {
            return Err(DomainError::Invalid("usage status is a short code".into()));
        }
        Ok(())
    }

    pub fn is_error(&self) -> bool {
        self.status != "ok"
    }
}

/// One bucket of getServingEndpointUsage.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageBucket {
    /// Bucket start, epoch milliseconds.
    pub start: i64,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub errors: i64,
    pub p50_ms: f64,
    pub p95_ms: f64,
}

/// The window [start, end) a usage request covers, and its bucket width:
/// hours up to two days, days beyond.
pub fn window(
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    now: DateTime<Utc>,
) -> Result<(DateTime<Utc>, DateTime<Utc>, Duration), DomainError> {
    let at = |ms: i64| {
        DateTime::from_timestamp_millis(ms)
            .ok_or_else(|| DomainError::Invalid(format!("{ms} is not a time")))
    };
    let end = end_ms.map(at).transpose()?.unwrap_or(now);
    let start = start_ms
        .map(at)
        .transpose()?
        .unwrap_or(end - Duration::hours(DEFAULT_WINDOW_HOURS));
    if start >= end {
        return Err(DomainError::Invalid(
            "start_time must be before end_time".into(),
        ));
    }
    if end - start > Duration::days(MAX_WINDOW_DAYS) {
        return Err(DomainError::Invalid(format!(
            "a usage window spans at most {MAX_WINDOW_DAYS} days"
        )));
    }
    let width = if end - start <= Duration::days(2) {
        Duration::hours(1)
    } else {
        Duration::days(1)
    };
    Ok((start, end, width))
}

/// The value at percentile `p` (0..=100) of sorted latencies, nearest rank.
fn percentile(sorted: &[i64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    let index = rank.clamp(1, sorted.len()) - 1;
    sorted[index] as f64
}

/// Fold events into buckets of `width` from `start`; only buckets with
/// requests are returned, oldest first.
pub fn buckets(events: &[UsageEvent], start: DateTime<Utc>, width: Duration) -> Vec<UsageBucket> {
    let width_ms = width.num_milliseconds().max(1);
    let origin = start.timestamp_millis();
    let mut groups: std::collections::BTreeMap<i64, Vec<&UsageEvent>> = Default::default();
    for e in events {
        let offset = (e.at.timestamp_millis() - origin).max(0) / width_ms;
        groups
            .entry(origin + offset * width_ms)
            .or_default()
            .push(e);
    }
    let mut out = Vec::with_capacity(groups.len());
    for (bucket_start, group) in groups {
        let mut latencies: Vec<i64> = group.iter().map(|e| e.latency_ms).collect();
        latencies.sort_unstable();
        out.push(UsageBucket {
            start: bucket_start,
            requests: group.len() as i64,
            input_tokens: group.iter().map(|e| e.input_tokens).sum(),
            output_tokens: group.iter().map(|e| e.output_tokens).sum(),
            errors: group.iter().filter(|e| e.is_error()).count() as i64,
            p50_ms: percentile(&latencies, 50.0),
            p95_ms: percentile(&latencies, 95.0),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(minutes: i64, latency: i64, status: &str) -> UsageEvent {
        UsageEvent {
            request_id: Uuid::new_v4(),
            endpoint_id: Uuid::nil(),
            principal: "ann".into(),
            served_entity: Some("a".into()),
            at: DateTime::<Utc>::UNIX_EPOCH + Duration::minutes(minutes),
            input_tokens: 10,
            output_tokens: 5,
            latency_ms: latency,
            status: status.into(),
        }
    }

    #[test]
    fn folds_events_into_hour_buckets_with_percentiles() {
        let mut events: Vec<UsageEvent> = (1..=20).map(|i| event(i, i * 10, "ok")).collect();
        events.push(event(70, 5, "RESOURCE_EXHAUSTED"));
        let b = buckets(&events, DateTime::<Utc>::UNIX_EPOCH, Duration::hours(1));
        assert_eq!(b.len(), 2);
        assert_eq!(
            (b[0].requests, b[0].input_tokens, b[0].output_tokens),
            (20, 200, 100)
        );
        assert_eq!((b[0].p50_ms, b[0].p95_ms), (100.0, 190.0));
        assert_eq!((b[1].start, b[1].errors), (3_600_000, 1));
    }

    #[test]
    fn windows_default_to_a_day_and_are_bounded() {
        let now = DateTime::<Utc>::UNIX_EPOCH + Duration::days(100);
        let (start, end, width) = window(None, None, now).unwrap();
        assert_eq!(
            (end - start, width),
            (Duration::hours(24), Duration::hours(1))
        );
        let week = now.timestamp_millis() - Duration::days(7).num_milliseconds();
        assert_eq!(window(Some(week), None, now).unwrap().2, Duration::days(1));
        assert!(window(Some(0), None, now).is_err());
        assert!(window(Some(now.timestamp_millis()), Some(0), now).is_err());
    }

    #[test]
    fn refuses_negative_counts_and_odd_statuses() {
        assert!(event(1, 1, "ok").validate().is_ok());
        assert!(event(1, -1, "ok").validate().is_err());
        assert!(event(1, 1, "drop table").validate().is_err());
    }
}
