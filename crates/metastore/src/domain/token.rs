//! Claims of the tokens the metastore signs: job tokens (a platform worker
//! acting for a job's run-as principal, internal) and data tokens (a browser
//! calling the query gateway). Signing lives behind the TokenSigner port.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lake_kernel::domain::{DomainError, Tenant};

/// Longest life of a data token (architecture data_paths.dashboard_query).
pub const DATA_TOKEN_MAX_SECS: i64 = 15 * 60;

/// `typ` of a job token (security review 2026-12-11, finding 11).
pub const JOB_TOKEN_TYPE: &str = "job";
/// `aud` of a job token: only the metastore accepts it.
pub const JOB_TOKEN_AUDIENCE: &str = "lake-metastore";
/// `typ` of a data token.
pub const DATA_TOKEN_TYPE: &str = "data";
/// `aud` of a data token: the query gateway (the metastore reads it only in
/// resolvePolicies, on the gateway's behalf).
pub const DATA_TOKEN_AUDIENCE: &str = "lake-query-gateway";

/// `job:<token>` claims. Unknown claims (such as group lists) are ignored:
/// membership is read from the directory (P-AUTHZ-03).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobTokenClaims {
    /// Token type, always `job`.
    pub typ: String,
    /// Audience, always `lake-metastore`.
    pub aud: String,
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

impl JobTokenClaims {
    /// Claims of a job token for `job` in `tenant`, acting as `sub`.
    pub fn new(sub: &str, tenant: Tenant, job: Uuid, exp: i64) -> Self {
        JobTokenClaims {
            typ: JOB_TOKEN_TYPE.to_string(),
            aud: JOB_TOKEN_AUDIENCE.to_string(),
            sub: sub.to_string(),
            acc: tenant.account_id,
            ws: tenant.workspace_id,
            job,
            exp,
        }
    }

    /// Whether the token was minted as a job token for the metastore.
    pub fn is_job_token(&self) -> bool {
        self.typ == JOB_TOKEN_TYPE && self.aud == JOB_TOKEN_AUDIENCE
    }
}

/// Data token claims, the shape the query gateway verifies (it reads sub,
/// ws and exp, and ignores the rest until it checks typ and aud as well).
/// From phase 5 (ADR-024) the metastore always sets `acc` and `fga_store`,
/// so the gateway checks in the caller's own store; a token without them
/// is the bootstrap account's (minted before phase 5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataTokenClaims {
    /// Token type, always `data`.
    pub typ: String,
    /// Audience, always `lake-query-gateway`.
    pub aud: String,
    /// Principal id (`user:<sub>` in the authorization model).
    pub sub: Uuid,
    /// Workspace id.
    pub ws: Uuid,
    /// Expiry, unix seconds.
    pub exp: i64,
    /// Account id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acc: Option<Uuid>,
    /// The account's OpenFGA store id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fga_store: Option<String>,
}

impl DataTokenClaims {
    pub fn new(sub: Uuid, ws: Uuid, exp: i64) -> Self {
        DataTokenClaims {
            typ: DATA_TOKEN_TYPE.to_string(),
            aud: DATA_TOKEN_AUDIENCE.to_string(),
            sub,
            ws,
            exp,
            acc: None,
            fga_store: None,
        }
    }

    /// The same claims bound to `account` and its authorization store.
    pub fn in_account(mut self, account: Uuid, fga_store: &str) -> Self {
        self.acc = Some(account);
        self.fga_store = Some(fga_store.to_string());
        self
    }

    /// Whether the token was minted as a data token for the query gateway.
    pub fn is_data_token(&self) -> bool {
        self.typ == DATA_TOKEN_TYPE && self.aud == DATA_TOKEN_AUDIENCE
    }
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
    fn claims_carry_their_type_and_audience() {
        let job = JobTokenClaims::new("alice", Tenant::dev(), Uuid::nil(), 1);
        assert!(job.is_job_token());
        let data = DataTokenClaims::new(Uuid::nil(), Uuid::nil(), 1);
        assert!(data.is_data_token());
        let mut swapped = data.clone();
        swapped.typ = JOB_TOKEN_TYPE.into();
        assert!(!swapped.is_data_token());
    }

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

/// `typ` of an OAuth access token (issueOAuthToken).
pub const ACCESS_TOKEN_TYPE: &str = "access";

/// `oauth:<token>` claims: a service principal's short-lived platform token
/// from the client-credentials grant, for one account and workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessTokenClaims {
    /// Token type, always `access`.
    pub typ: String,
    /// Audience, always `lake-metastore`.
    pub aud: String,
    /// The service principal's application id.
    pub sub: String,
    pub acc: Uuid,
    pub ws: Uuid,
    /// Expiry, unix seconds.
    pub exp: i64,
}

impl AccessTokenClaims {
    pub fn new(sub: &str, tenant: Tenant, exp: i64) -> Self {
        AccessTokenClaims {
            typ: ACCESS_TOKEN_TYPE.to_string(),
            aud: JOB_TOKEN_AUDIENCE.to_string(),
            sub: sub.to_string(),
            acc: tenant.account_id,
            ws: tenant.workspace_id,
            exp,
        }
    }

    /// Whether the token was minted as an access token for the metastore.
    pub fn is_access_token(&self) -> bool {
        self.typ == ACCESS_TOKEN_TYPE && self.aud == JOB_TOKEN_AUDIENCE
    }
}
