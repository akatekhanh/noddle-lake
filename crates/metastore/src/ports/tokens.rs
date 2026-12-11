//! Signed tokens the metastore issues (job tokens for workers, data tokens for
//! the query gateway). Keys come from the environment, never from code.

use chrono::{DateTime, Utc};

use crate::application::AppResult;
use crate::domain::{DataTokenClaims, JobTokenClaims};

pub trait TokenSigner: Send + Sync {
    /// The token part of `job:<token>`.
    fn sign_job(&self, claims: &JobTokenClaims) -> AppResult<String>;
    /// Verify signature and expiry of the token part of `job:<token>`.
    fn verify_job(&self, token: &str, now: DateTime<Utc>) -> AppResult<JobTokenClaims>;
    fn sign_data(&self, claims: &DataTokenClaims) -> AppResult<String>;
    /// Verify signature and expiry of a data token (resolvePolicies only).
    fn verify_data(&self, token: &str, now: DateTime<Utc>) -> AppResult<DataTokenClaims>;
}
