//! Claims of the tokens the metastore signs: job tokens (a platform worker
//! acting for a job's run-as principal, internal) and data tokens (a browser
//! calling the query gateway). Signing lives behind the TokenSigner port.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::DomainError;

/// Longest life of a data token (architecture data_paths.dashboard_query).
pub const DATA_TOKEN_MAX_SECS: i64 = 15 * 60;

/// `job:<token>` claims. Unknown claims (such as group lists) are ignored:
/// membership is read from the directory (P-AUTHZ-03).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobTokenClaims {
    /// Run-as principal name.
    pub sub: String,
    /// Account id.
    pub acc: Uuid,
    /// Workspace id the job runs in.
    pub ws: Uuid,
    /// Job id.
    pub job: Uuid,
    /// Expiry, unix seconds.
    pub exp: i64,
}

/// Data token claims, the exact shape the query gateway verifies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataTokenClaims {
    /// Principal id (`user:<sub>` in the authorization model).
    pub sub: Uuid,
    /// Workspace id.
    pub ws: Uuid,
    /// Expiry, unix seconds.
    pub exp: i64,
}

/// Expiry of a data token asked to live `ttl_secs` (default and cap: 15 minutes).
pub fn data_token_expiry(
    now: DateTime<Utc>,
    ttl_secs: Option<i64>,
) -> Result<DateTime<Utc>, DomainError> {
    let ttl = ttl_secs.unwrap_or(DATA_TOKEN_MAX_SECS);
    if !(1..=DATA_TOKEN_MAX_SECS).contains(&ttl) {
        return Err(DomainError::Invalid(format!(
            "ttl_seconds must be between 1 and {DATA_TOKEN_MAX_SECS}"
        )));
    }
    Ok(now + Duration::seconds(ttl))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_tokens_live_at_most_fifteen_minutes() {
        let now = Utc::now();
        assert_eq!(
            data_token_expiry(now, None).unwrap(),
            now + Duration::minutes(15)
        );
        assert!(data_token_expiry(now, Some(901)).is_err());
        assert!(data_token_expiry(now, Some(0)).is_err());
    }
}
