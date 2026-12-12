//! Audit events (business-spec audit): one per API call, append-only. The
//! HTTP edge describes the call; these rules decide what of it is kept.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

/// Request bodies longer than this are kept as `{"truncated": true}`.
pub const MAX_REQUEST_PARAMS_BYTES: usize = 16 * 1024;
/// User agents are cut off past this many characters.
pub const MAX_USER_AGENT_CHARS: usize = 256;
/// The action and service of a path no operation serves.
pub const UNKNOWN: &str = "unknown";

/// One API call as the audit log keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditEvent {
    pub event_id: Uuid,
    pub event_time: DateTime<Utc>,
    pub account_id: Uuid,
    /// The calling workspace; None when the call failed authentication.
    pub workspace_id: Option<Uuid>,
    /// None when the call failed authentication.
    pub principal: Option<String>,
    /// A platform job worker (or the query gateway) acting for the principal.
    pub internal: bool,
    /// The job a job token belongs to.
    pub job_id: Option<Uuid>,
    pub source_address: Option<String>,
    pub user_agent: Option<String>,
    /// The operation's first API tag, or `unknown`.
    pub service: String,
    /// The operationId, or `unknown`.
    pub action: String,
    pub method: String,
    pub path: String,
    pub status_code: i32,
    pub error_code: Option<String>,
    /// JSON body of an operation marked x-audit-request-body.
    pub request_params: Option<Value>,
}

/// The request parameters kept for a marked operation: its JSON body as
/// sent, `{"truncated": true}` past 16 KiB or when it is not JSON, nothing
/// for an empty body.
pub fn request_params(body: &[u8]) -> Option<Value> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    if body.len() > MAX_REQUEST_PARAMS_BYTES {
        return Some(json!({ "truncated": true }));
    }
    Some(serde_json::from_slice(body).unwrap_or_else(|_| json!({ "truncated": true })))
}

/// The user agent as kept: at most 256 characters.
pub fn user_agent(raw: &str) -> String {
    raw.chars().take(MAX_USER_AGENT_CHARS).collect()
}

/// The outcome filter of the listings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Status below 400.
    Success,
    /// Status 400 and above.
    Failure,
}

impl Outcome {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "success" => Ok(Outcome::Success),
            "failure" => Ok(Outcome::Failure),
            other => Err(DomainError::Invalid(format!(
                "outcome must be success or failure, not {other:?}"
            ))),
        }
    }

    /// Whether an event with this status has this outcome.
    pub fn holds(self, status_code: i32) -> bool {
        (status_code < 400) == (self == Outcome::Success)
    }
}

/// Position in the listing order: event_time, then event_id, both descending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditKey {
    pub event_time: DateTime<Utc>,
    pub event_id: Uuid,
}

impl AuditKey {
    pub fn of(e: &AuditEvent) -> Self {
        AuditKey {
            event_time: e.event_time,
            event_id: e.event_id,
        }
    }

    /// `<event_time in microseconds>:<event_id>` (microseconds: what Postgres keeps).
    pub fn encode(&self) -> String {
        format!("{}:{}", self.event_time.timestamp_micros(), self.event_id)
    }

    pub fn decode(raw: &str) -> Result<Self, DomainError> {
        let bad = || DomainError::Invalid("malformed page_token".into());
        let (micros, id) = raw.split_once(':').ok_or_else(bad)?;
        let micros: i64 = micros.parse().map_err(|_| bad())?;
        Ok(AuditKey {
            event_time: DateTime::from_timestamp_micros(micros).ok_or_else(bad)?,
            event_id: Uuid::parse_str(id).map_err(|_| bad())?,
        })
    }
}

/// One listing fetch: the account's events matching every filter given,
/// strictly after `after`, newest first, at most `limit`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuditQuery {
    pub workspace_id: Option<Uuid>,
    pub principal: Option<String>,
    pub action: Option<String>,
    pub outcome: Option<Outcome>,
    /// Inclusive.
    pub start: Option<DateTime<Utc>>,
    /// Exclusive.
    pub end: Option<DateTime<Utc>>,
    pub after: Option<AuditKey>,
    pub limit: usize,
}

impl AuditQuery {
    /// Whether `e` matches the filters and the position (the fakes' and the
    /// documentation's reading of the query; Postgres runs the same in SQL).
    pub fn matches(&self, e: &AuditEvent) -> bool {
        self.workspace_id.is_none_or(|w| e.workspace_id == Some(w))
            && self
                .principal
                .as_deref()
                .is_none_or(|p| e.principal.as_deref() == Some(p))
            && self.action.as_deref().is_none_or(|a| e.action == a)
            && self.outcome.is_none_or(|o| o.holds(e.status_code))
            && self.start.is_none_or(|s| e.event_time >= s)
            && self.end.is_none_or(|t| e.event_time < t)
            && self
                .after
                .is_none_or(|k| (e.event_time, e.event_id) < (k.event_time, k.event_id))
    }
}

/// A support-access call's params name its grant (AC-PLAT-02): the
/// principal is `support:<staff>`, `support_access_id` the grant.
pub fn with_support(params: Option<Value>, grant: Option<Uuid>) -> Option<Value> {
    let Some(grant) = grant else {
        return params;
    };
    let mut map = match params {
        Some(Value::Object(map)) => map,
        Some(other) => {
            let mut map = Map::new();
            map.insert("body".into(), other);
            map
        }
        None => Map::new(),
    };
    map.insert("support_access_id".into(), json!(grant.to_string()));
    Some(Value::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_are_kept_as_json_up_to_16_kib() {
        assert_eq!(request_params(b""), None);
        assert_eq!(request_params(b"  \n"), None);
        assert_eq!(
            request_params(br#"{"name":"c"}"#),
            Some(json!({ "name": "c" }))
        );
        assert_eq!(
            request_params(b"not json"),
            Some(json!({ "truncated": true }))
        );
        let big = format!(
            r#"{{"comment":"{}"}}"#,
            "x".repeat(MAX_REQUEST_PARAMS_BYTES)
        );
        assert_eq!(
            request_params(big.as_bytes()),
            Some(json!({ "truncated": true }))
        );
    }

    #[test]
    fn user_agents_are_cut_at_256_characters() {
        assert_eq!(user_agent("curl/8"), "curl/8");
        assert_eq!(user_agent(&"é".repeat(300)).chars().count(), 256);
    }

    #[test]
    fn keys_round_trip_and_outcomes_split_at_400() {
        let key = AuditKey {
            event_time: DateTime::from_timestamp_micros(1_765_000_000_123_456).unwrap(),
            event_id: Uuid::from_u128(9),
        };
        assert_eq!(AuditKey::decode(&key.encode()).unwrap(), key);
        assert!(AuditKey::decode("x:y").is_err());
        assert!(Outcome::Success.holds(204) && !Outcome::Success.holds(401));
        assert!(Outcome::Failure.holds(500) && !Outcome::Failure.holds(399));
        assert!(Outcome::parse("maybe").is_err());
    }

    // covers("AC-PLAT-02")
    #[test]
    fn support_calls_name_their_grant() {
        let grant = Uuid::from_u128(7);
        assert_eq!(with_support(None, None), None);
        assert_eq!(
            with_support(None, Some(grant)),
            Some(json!({ "support_access_id": grant.to_string() }))
        );
        assert_eq!(
            with_support(Some(json!({ "a": 1 })), Some(grant)),
            Some(json!({ "a": 1, "support_access_id": grant.to_string() }))
        );
    }
}
