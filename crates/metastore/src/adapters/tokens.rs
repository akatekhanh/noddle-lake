//! HMAC-SHA256 signed tokens (TokenSigner port).
//!
//! Wire format, shared with the query gateway:
//!   token = base64url(claims JSON) "." base64url(HMAC-SHA256(key, first segment))
//! base64url without padding; the MAC covers the ASCII bytes of the first
//! segment; the key is the UTF-8 bytes of the environment variable
//! (LAKE_TOKEN_KEY for job tokens, LAKE_DATA_TOKEN_KEY for data tokens).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;

use crate::application::{AppError, AppResult};
use crate::domain::{DataTokenClaims, JobTokenClaims};
use crate::ports::TokenSigner;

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
        if claims.exp <= now.timestamp() {
            return Err(AppError::Unauthenticated("token expired".into()));
        }
        Ok(claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn claims(exp: i64) -> JobTokenClaims {
        JobTokenClaims {
            sub: "alice".into(),
            acc: Uuid::nil(),
            ws: Uuid::nil(),
            job: Uuid::nil(),
            exp,
        }
    }

    #[test]
    fn job_tokens_round_trip_and_reject_tampering() {
        let t = HmacTokens::new(Some("k1"), None);
        let now = Utc::now();
        let token = t.sign_job(&claims(now.timestamp() + 60)).unwrap();
        assert_eq!(t.verify_job(&token, now).unwrap().sub, "alice");
        let other = HmacTokens::new(Some("k2"), None);
        assert!(other.verify_job(&token, now).is_err(), "wrong key");
        let (body, _) = token.split_once('.').unwrap();
        assert!(t.verify_job(&format!("{body}.AAAA"), now).is_err());
        let old = t.sign_job(&claims(now.timestamp() - 1)).unwrap();
        assert!(t.verify_job(&old, now).is_err(), "expired");
        assert!(
            t.sign_data(&DataTokenClaims {
                sub: Uuid::nil(),
                ws: Uuid::nil(),
                exp: 0
            })
            .is_err()
        );
    }

    #[test]
    fn data_token_claims_have_the_gateway_shape() {
        let t = HmacTokens::new(None, Some("d"));
        let token = t
            .sign_data(&DataTokenClaims {
                sub: Uuid::nil(),
                ws: Uuid::nil(),
                exp: 7,
            })
            .unwrap();
        let v: serde_json::Value = verify(b"d", &token).unwrap();
        assert_eq!(v["exp"], 7);
        assert_eq!(v.as_object().unwrap().len(), 3, "exactly sub, ws, exp");
        let now = chrono::DateTime::from_timestamp(5, 0).unwrap();
        assert_eq!(t.verify_data(&token, now).unwrap().exp, 7);
        let later = chrono::DateTime::from_timestamp(7, 0).unwrap();
        assert!(t.verify_data(&token, later).is_err(), "expired");
        assert!(
            HmacTokens::new(None, Some("e"))
                .verify_data(&token, now)
                .is_err()
        );
    }
}
