//! Data tokens (shared interface with the metastore's createDataToken):
//!   token = base64url(claims JSON) "." base64url(HMAC-SHA256(key, first segment))
//! base64url without padding; claims {sub: principal id, ws: workspace id,
//! exp: unix seconds}. The token names a principal; it grants nothing.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct DataClaims {
    /// Principal id: `user:<sub>` in the authorization model.
    pub sub: Uuid,
    /// The workspace the token was issued in.
    pub ws: Uuid,
    /// Expiry, unix seconds.
    pub exp: i64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TokenError {
    #[error("invalid data token")]
    Invalid,
    #[error("data token expired")]
    Expired,
}

/// Checks the signature and expiry; `now` is unix seconds.
pub fn verify(key: &[u8], token: &str, now: i64) -> Result<DataClaims, TokenError> {
    let (body, signature) = token.split_once('.').ok_or(TokenError::Invalid)?;
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| TokenError::Invalid)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|_| TokenError::Invalid)?;
    mac.update(body.as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| TokenError::Invalid)?;
    let json = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| TokenError::Invalid)?;
    let claims: DataClaims = serde_json::from_slice(&json).map_err(|_| TokenError::Invalid)?;
    if claims.exp <= now {
        return Err(TokenError::Expired);
    }
    Ok(claims)
}

#[cfg(test)]
pub(crate) fn sign_for_tests(key: &[u8], claims: &serde_json::Value) -> String {
    let body = URL_SAFE_NO_PAD.encode(claims.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
    mac.update(body.as_bytes());
    format!(
        "{body}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KEY: &[u8] = b"dev-data-key";

    fn claims(exp: i64) -> serde_json::Value {
        json!({"sub": Uuid::nil(), "ws": Uuid::max(), "exp": exp})
    }

    #[test]
    fn accepts_a_signed_live_token() {
        let token = sign_for_tests(KEY, &claims(200));
        let c = verify(KEY, &token, 100).unwrap();
        assert_eq!(c.ws, Uuid::max());
    }

    #[test]
    fn refuses_tampered_foreign_and_expired_tokens() {
        let token = sign_for_tests(KEY, &claims(200));
        assert_eq!(verify(b"other", &token, 100), Err(TokenError::Invalid));
        let forged = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(claims(999).to_string()),
            token.split('.').nth(1).unwrap()
        );
        assert_eq!(verify(KEY, &forged, 100), Err(TokenError::Invalid));
        assert_eq!(verify(KEY, &token, 200), Err(TokenError::Expired));
        assert_eq!(verify(KEY, "dev:alice", 100), Err(TokenError::Invalid));
    }
}
