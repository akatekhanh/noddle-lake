//! Signed tokens the metastore issues (job tokens for workers, data tokens for
//! the query gateway). Keys come from the environment, never from code.

use chrono::{DateTime, Utc};

use crate::domain::{AccessTokenClaims, DataTokenClaims, JobTokenClaims};
use lake_kernel::application::AppResult;

pub trait TokenSigner: Send + Sync {
    /// The token part of `job:<token>`.
    fn sign_job(&self, claims: &JobTokenClaims) -> AppResult<String>;
    /// Verify signature and expiry of the token part of `job:<token>`.
    fn verify_job(&self, token: &str, now: DateTime<Utc>) -> AppResult<JobTokenClaims>;
    fn sign_data(&self, claims: &DataTokenClaims) -> AppResult<String>;
    /// Verify signature and expiry of a data token (resolvePolicies only).
    fn verify_data(&self, token: &str, now: DateTime<Utc>) -> AppResult<DataTokenClaims>;
    /// Verify the query gateway's service token (domain::gateway); refused
    /// unless the signer holds the data-token key.
    fn verify_gateway(&self, token: &str, now: DateTime<Utc>) -> AppResult<()> {
        let _ = (token, now);
        Err(lake_kernel::application::AppError::Unauthenticated(
            "the gateway channel is not enabled".into(),
        ))
    }
    /// The token part of `oauth:<token>` (issueOAuthToken).
    fn sign_access(&self, claims: &AccessTokenClaims) -> AppResult<String> {
        let _ = claims;
        Err(lake_kernel::application::AppError::Unauthenticated(
            "access tokens are not enabled".into(),
        ))
    }
    /// Verify signature, type and expiry of an access token.
    fn verify_access(&self, token: &str, now: DateTime<Utc>) -> AppResult<AccessTokenClaims> {
        let _ = (token, now);
        Err(lake_kernel::application::AppError::Unauthenticated(
            "access tokens are not enabled".into(),
        ))
    }
}
