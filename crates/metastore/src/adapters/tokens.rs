//! HMAC-SHA256 signed tokens (TokenSigner port).
//!
//! Wire format, shared with the query gateway:
//!   token = base64url(claims JSON) "." base64url(HMAC-SHA256(key, first segment))
//! base64url without padding; the MAC covers the ASCII bytes of the first
//! segment; the key is the UTF-8 bytes of the environment variable
//! (LAKE_TOKEN_KEY for job tokens, LAKE_DATA_TOKEN_KEY for data tokens).
//! Claims carry `typ` (`job` / `data`) and `aud` (`lake-metastore` /
//! `lake-query-gateway`), checked on every verify, so one kind of token is
//! never accepted as the other even if the keys were mixed up.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;

use crate::domain::{AccessTokenClaims, DataTokenClaims, JobTokenClaims};
use crate::ports::TokenSigner;
use lake_kernel::application::{AppError, AppResult};

type HmacSha256 = Hmac<Sha256>;

/// Signing keys; a missing key disables that token kind.
pub struct HmacTokens {
    job_key: Option<Vec<u8>>,
    data_key: Option<Vec<u8>>,
}

impl HmacTokens {
    pub fn new(job_key: Option<&str>, data_key: Option<&str>) -> Self {
        let key = |k: Option<&str>| k.filter(|k| !k.is_empty()).map(|k| k.as_bytes().to_vec());
        HmacTokens {
            job_key: key(job_key),
            data_key: key(data_key),
        }
    }

    pub fn signs_job_tokens(&self) -> bool {
        self.job_key.is_some()
    }
}

/// Shortest accepted signing key, in bytes (security review 2026-12-11).
pub const MIN_KEY_BYTES: usize = 32;

/// Startup rule for the two signing keys: each one set is at least
/// MIN_KEY_BYTES long, and they differ. Returns what is wrong; never the keys.
pub fn check_keys(job_key: Option<&str>, data_key: Option<&str>) -> Result<(), String> {
    let job_key = job_key.filter(|k| !k.is_empty());
    let data_key = data_key.filter(|k| !k.is_empty());
    for (var, key) in [
        ("LAKE_TOKEN_KEY", job_key),
        ("LAKE_DATA_TOKEN_KEY", data_key),
    ] {
        if key.is_some_and(|k| k.len() < MIN_KEY_BYTES) {
            return Err(format!("{var} must be at least {MIN_KEY_BYTES} bytes"));
        }
    }
    if let (Some(a), Some(b)) = (job_key, data_key)
        && a == b
    {
        return Err("LAKE_TOKEN_KEY and LAKE_DATA_TOKEN_KEY must differ".into());
    }
    Ok(())
}

fn mac(key: &[u8], body: &str) -> AppResult<HmacSha256> {
    let mut mac = HmacSha256::new_from_slice(key)
        .map_err(|_| AppError::internal("token key has an invalid length"))?;
    mac.update(body.as_bytes());
    Ok(mac)
}

/// Sign `claims` with `key` in the wire format above.
pub fn sign<C: Serialize>(key: &[u8], claims: &C) -> AppResult<String> {
    let json = serde_json::to_vec(claims).map_err(anyhow::Error::from)?;
    let body = URL_SAFE_NO_PAD.encode(json);
    let signature = URL_SAFE_NO_PAD.encode(mac(key, &body)?.finalize().into_bytes());
    Ok(format!("{body}.{signature}"))
}

/// Verify the signature and decode the claims (expiry is the caller's rule).
pub fn verify<C: DeserializeOwned>(key: &[u8], token: &str) -> AppResult<C> {
    let invalid = || AppError::Unauthenticated("invalid token".into());
    let (body, signature) = token.split_once('.').ok_or_else(invalid)?;
    let signature = URL_SAFE_NO_PAD.decode(signature).map_err(|_| invalid())?;
    mac(key, body)?
        .verify_slice(&signature)
        .map_err(|_| invalid())?;
    let json = URL_SAFE_NO_PAD.decode(body).map_err(|_| invalid())?;
    serde_json::from_slice(&json).map_err(|_| invalid())
}

fn required<'a>(key: &'a Option<Vec<u8>>, var: &str) -> AppResult<&'a [u8]> {
    key.as_deref()
        .ok_or_else(|| AppError::internal(format!("{var} is not set")))
}

impl TokenSigner for HmacTokens {
    fn sign_access(&self, claims: &AccessTokenClaims) -> AppResult<String> {
        sign(required(&self.job_key, "LAKE_TOKEN_KEY")?, claims)
    }

    fn verify_access(&self, token: &str, now: DateTime<Utc>) -> AppResult<AccessTokenClaims> {
        let Some(key) = self.job_key.as_deref() else {
            return Err(AppError::Unauthenticated(
                "access tokens are not enabled".into(),
            ));
        };
        let claims: AccessTokenClaims = verify(key, token)?;
        if !claims.is_access_token() || claims.exp <= now.timestamp() {
            return Err(AppError::Unauthenticated("invalid or expired token".into()));
        }
        Ok(claims)
    }

    fn sign_job(&self, claims: &JobTokenClaims) -> AppResult<String> {
        sign(required(&self.job_key, "LAKE_TOKEN_KEY")?, claims)
    }

    fn verify_job(&self, token: &str, now: DateTime<Utc>) -> AppResult<JobTokenClaims> {
        let Some(key) = self.job_key.as_deref() else {
            return Err(AppError::Unauthenticated(
                "job tokens are not enabled".into(),
            ));
        };
        let claims: JobTokenClaims = verify(key, token)?;
        if !claims.is_job_token() {
            return Err(AppError::Unauthenticated("invalid token".into()));
        }
        if claims.exp <= now.timestamp() {
            return Err(AppError::Unauthenticated("token expired".into()));
        }
        Ok(claims)
    }

    fn sign_data(&self, claims: &DataTokenClaims) -> AppResult<String> {
        sign(required(&self.data_key, "LAKE_DATA_TOKEN_KEY")?, claims)
    }

    fn verify_data(&self, token: &str, now: DateTime<Utc>) -> AppResult<DataTokenClaims> {
        let Some(key) = self.data_key.as_deref() else {
            return Err(AppError::Unauthenticated(
                "data tokens are not enabled".into(),
            ));
        };
        let claims: DataTokenClaims = verify(key, token)?;
        if !claims.is_data_token() {
            return Err(AppError::Unauthenticated("invalid token".into()));
        }
        if claims.exp <= now.timestamp() {
            return Err(AppError::Unauthenticated("token expired".into()));
        }
        Ok(claims)
    }

    fn verify_gateway(&self, token: &str, now: DateTime<Utc>) -> AppResult<()> {
        let Some(key) = self.data_key.as_deref() else {
            return Err(AppError::Unauthenticated(
                "the gateway channel is not enabled".into(),
            ));
        };
        let claims: crate::domain::gateway::GatewayClaims = verify(key, token)?;
        if !claims.is_valid_at(now.timestamp()) {
            return Err(AppError::Unauthenticated("invalid gateway token".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lake_kernel::domain::Tenant;
    use uuid::Uuid;

    const K1: &str = "test-job-key-0123456789abcdef0123";
    const K2: &str = "test-data-key-0123456789abcdef012";

    fn claims(exp: i64) -> JobTokenClaims {
        JobTokenClaims::new("alice", Tenant::dev(), Uuid::nil(), exp)
    }

    #[test]
    fn job_tokens_round_trip_and_reject_tampering() {
        let t = HmacTokens::new(Some(K1), None);
        let now = Utc::now();
        let token = t.sign_job(&claims(now.timestamp() + 60)).unwrap();
        assert_eq!(t.verify_job(&token, now).unwrap().sub, "alice");
        let other = HmacTokens::new(Some(K2), None);
        assert!(other.verify_job(&token, now).is_err(), "wrong key");
        let (body, _) = token.split_once('.').unwrap();
        assert!(t.verify_job(&format!("{body}.AAAA"), now).is_err());
        let old = t.sign_job(&claims(now.timestamp() - 1)).unwrap();
        assert!(t.verify_job(&old, now).is_err(), "expired");
        let data = DataTokenClaims::new(Uuid::nil(), Uuid::nil(), 0);
        assert!(t.sign_data(&data).is_err());
    }

    #[test]
    fn data_token_claims_have_the_gateway_shape() {
        let t = HmacTokens::new(None, Some(K2));
        let token = t
            .sign_data(
                &DataTokenClaims::new(Uuid::nil(), Uuid::nil(), 7)
                    .in_account(Uuid::nil(), "store-1"),
            )
            .unwrap();
        let v: serde_json::Value = verify(K2.as_bytes(), &token).unwrap();
        assert_eq!(v["exp"], 7);
        assert_eq!(
            (v["typ"].as_str(), v["aud"].as_str()),
            (Some("data"), Some("lake-query-gateway"))
        );
        assert_eq!(
            v.as_object().unwrap().len(),
            7,
            "sub, ws, exp, typ, aud, acc, fga_store"
        );
        assert_eq!(v["fga_store"], "store-1");
        let now = chrono::DateTime::from_timestamp(5, 0).unwrap();
        assert_eq!(t.verify_data(&token, now).unwrap().exp, 7);
        let later = chrono::DateTime::from_timestamp(7, 0).unwrap();
        assert!(t.verify_data(&token, later).is_err(), "expired");
        assert!(
            HmacTokens::new(None, Some(K1))
                .verify_data(&token, now)
                .is_err()
        );
    }

    #[test]
    fn a_token_of_one_type_is_refused_as_the_other_even_with_one_key() {
        let now = Utc::now();
        let exp = now.timestamp() + 60;
        // Two kinds signed with the same bytes: only typ/aud tell them apart.
        let t = HmacTokens::new(Some(K1), Some(K1));
        let data = t
            .sign_data(&DataTokenClaims::new(Uuid::nil(), Uuid::nil(), exp))
            .unwrap();
        assert!(t.verify_job(&data, now).is_err());
        let job = t.sign_job(&claims(exp)).unwrap();
        assert!(t.verify_data(&job, now).is_err());
        let mut forged = claims(exp);
        forged.aud = "lake-query-gateway".into();
        let forged = sign(K1.as_bytes(), &forged).unwrap();
        assert!(t.verify_job(&forged, now).is_err(), "wrong audience");
        let untyped = sign(K1.as_bytes(), &serde_json::json!({"sub": "alice", "acc": Uuid::nil(), "ws": Uuid::nil(), "job": Uuid::nil(), "exp": exp})).unwrap();
        assert!(t.verify_job(&untyped, now).is_err(), "no typ claim");
    }

    #[test]
    fn gateway_tokens_and_data_tokens_never_pass_as_each_other() {
        let t = HmacTokens::new(Some(K1), Some(K2));
        let now = Utc::now();
        let claims = crate::domain::gateway::GatewayClaims::new(now.timestamp() + 60);
        let gateway = sign(K2.as_bytes(), &claims).unwrap();
        assert!(t.verify_gateway(&gateway, now).is_ok());
        assert!(t.verify_data(&gateway, now).is_err());
        let data = t
            .sign_data(&DataTokenClaims::new(
                Uuid::new_v4(),
                Uuid::new_v4(),
                now.timestamp() + 60,
            ))
            .unwrap();
        assert!(t.verify_gateway(&data, now).is_err());
        let forged = sign(K1.as_bytes(), &claims).unwrap();
        assert!(t.verify_gateway(&forged, now).is_err(), "wrong key");
    }

    #[test]
    fn keys_must_be_long_and_distinct() {
        assert!(check_keys(Some(K1), Some(K2)).is_ok());
        assert!(check_keys(None, None).is_ok());
        assert!(check_keys(Some(K1), None).is_ok());
        assert!(check_keys(Some("short"), Some(K2)).is_err());
        assert!(check_keys(Some(K1), Some("short")).is_err());
        let err = check_keys(Some(K1), Some(K1)).unwrap_err();
        assert!(err.contains("differ") && !err.contains(K1), "{err}");
    }
}
