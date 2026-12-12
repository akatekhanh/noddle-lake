//! Data tokens (shared interface with the metastore's createDataToken):
//!   token = base64url(claims JSON) "." base64url(HMAC-SHA256(key, first segment))
//! base64url without padding; claims {sub: principal id, ws: workspace id,
//! exp: unix seconds, typ: "data", aud: "lake-query-gateway"} and, from
//! phase 5, {acc: account id, fga_store: the account's OpenFGA store id}.
//! The token names a principal; it grants nothing. `typ` and `aud` keep a
//! job token (typ "job", aud "lake-metastore") from ever passing as a data
//! token.
//!
//! The account travels in the token (ADR-024). Each account has its own
//! OpenFGA store, whose id only the metastore knows (it is kept on the
//! account row), so the metastore names it in the token it signs. `acc` and
//! `fga_store` come together or not at all; a token without them is the
//! bootstrap account's, which the query service accepts only while it is
//! configured for it (openapi DataToken).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use uuid::Uuid;

/// The `typ` claim of a data token.
pub const DATA_TYPE: &str = "data";
/// The `aud` claim of a data token: this gateway.
pub const AUDIENCE: &str = "lake-query-gateway";
/// Shortest HMAC key the gateway accepts (finding 11).
pub const MIN_KEY_BYTES: usize = 32;
/// Longest OpenFGA store id accepted (OpenFGA ids are 26-character ULIDs).
const MAX_STORE_ID: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct DataClaims {
    /// Principal id: `user:<sub>` in the authorization model.
    pub sub: Uuid,
    /// The account the principal and the workspace belong to (phase 5).
    pub acc: Option<Uuid>,
    /// The workspace the token was issued in.
    pub ws: Uuid,
    /// The account's OpenFGA store id (phase 5).
    pub fga_store: Option<String>,
    /// Expiry, unix seconds.
    pub exp: i64,
    /// Token type; must be `DATA_TYPE`.
    pub typ: String,
    /// Audience; must be `AUDIENCE`.
    pub aud: String,
}

/// Whose account a verified token speaks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenAccount<'a> {
    /// A phase-5 token: the account and its OpenFGA store.
    Account { id: Uuid, store: &'a str },
    /// A token without account claims: the bootstrap account's.
    Bootstrap,
}

impl DataClaims {
    /// The account the token names (verify guarantees both claims or none).
    pub fn account(&self) -> TokenAccount<'_> {
        match (self.acc, self.fga_store.as_deref()) {
            (Some(id), Some(store)) => TokenAccount::Account { id, store },
            _ => TokenAccount::Bootstrap,
        }
    }

    /// Both account claims, or neither; a store id is a plain name.
    fn account_claims_valid(&self) -> bool {
        match (self.acc, self.fga_store.as_deref()) {
            (Some(_), Some(store)) => is_store_id(store),
            (None, None) => true,
            _ => false,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TokenError {
    #[error("invalid data token")]
    Invalid,
    #[error("data token expired")]
    Expired,
}

/// Checks the signature, type, audience and expiry; `now` is unix seconds.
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
    if claims.typ != DATA_TYPE || claims.aud != AUDIENCE || !claims.account_claims_valid() {
        return Err(TokenError::Invalid);
    }
    if claims.exp <= now {
        return Err(TokenError::Expired);
    }
    Ok(claims)
}

/// `typ` and `aud` of the gateway's service token: what the gateway presents
/// on the control plane's gateway channel, signed with the data-token key
/// (the one secret the gateway and the metastore already share; a browser
/// holding a data token cannot make one).
pub const SERVICE_TYPE: &str = "gateway";
pub const SERVICE_AUDIENCE: &str = "lake-metastore";
/// Life of one service token, in seconds.
pub const SERVICE_TTL_SECS: i64 = 60;

/// A service token valid from `now` (unix seconds) for SERVICE_TTL_SECS.
pub fn sign_service(key: &[u8], now: i64) -> Result<String, TokenError> {
    let claims = serde_json::json!({
        "typ": SERVICE_TYPE,
        "aud": SERVICE_AUDIENCE,
        "sub": AUDIENCE,
        "exp": now + SERVICE_TTL_SECS,
    });
    let body = URL_SAFE_NO_PAD.encode(claims.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|_| TokenError::Invalid)?;
    mac.update(body.as_bytes());
    Ok(format!(
        "{body}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    ))
}

/// A plain store id (it becomes a URL path segment).
fn is_store_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_STORE_ID && id.bytes().all(|b| b.is_ascii_alphanumeric())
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
        json!({"sub": Uuid::nil(), "acc": Uuid::nil(), "ws": Uuid::max(), "fga_store": "01JSTORE", "exp": exp, "typ": DATA_TYPE, "aud": AUDIENCE})
    }

    #[test]
    fn accepts_a_signed_live_token() {
        let token = sign_for_tests(KEY, &claims(200));
        let c = verify(KEY, &token, 100).unwrap();
        assert_eq!(c.ws, Uuid::max());
        assert_eq!(
            c.account(),
            TokenAccount::Account {
                id: Uuid::nil(),
                store: "01JSTORE"
            }
        );
    }

    #[test]
    fn a_token_without_account_claims_is_the_bootstrap_accounts() {
        let mut c = claims(200);
        if let Some(map) = c.as_object_mut() {
            map.remove("acc");
            map.remove("fga_store");
        }
        let token = sign_for_tests(KEY, &c);
        let verified = verify(KEY, &token, 100).unwrap();
        assert_eq!(verified.account(), TokenAccount::Bootstrap);
    }

    #[test]
    fn refuses_half_an_account_or_an_odd_store() {
        for field in ["acc", "fga_store"] {
            let mut c = claims(200);
            if let Some(map) = c.as_object_mut() {
                map.remove(field);
            }
            let token = sign_for_tests(KEY, &c);
            assert_eq!(
                verify(KEY, &token, 100),
                Err(TokenError::Invalid),
                "{field}"
            );
        }
        for store in ["", "../stores", "a/b", &"x".repeat(65)] {
            let mut c = claims(200);
            c["fga_store"] = json!(store);
            let token = sign_for_tests(KEY, &c);
            assert_eq!(
                verify(KEY, &token, 100),
                Err(TokenError::Invalid),
                "{store}"
            );
        }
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

    #[test]
    fn a_service_token_never_passes_as_a_data_token() {
        let token = sign_service(KEY, 100).unwrap();
        assert_eq!(verify(KEY, &token, 100), Err(TokenError::Invalid));
        let (body, _) = token.split_once('.').unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
        assert_eq!(claims["typ"], SERVICE_TYPE);
        assert_eq!(claims["aud"], SERVICE_AUDIENCE);
        assert_eq!(claims["exp"], 100 + SERVICE_TTL_SECS);
    }

    #[test]
    fn refuses_job_tokens_wrong_audiences_and_untyped_tokens() {
        let with = |field: &str, value: serde_json::Value| {
            let mut c = claims(200);
            c[field] = value;
            sign_for_tests(KEY, &c)
        };
        let job = with("typ", json!("job"));
        let metastore = with("aud", json!("lake-metastore"));
        let mut untyped = claims(200);
        if let Some(map) = untyped.as_object_mut() {
            map.remove("typ");
            map.remove("aud");
        }
        let untyped = sign_for_tests(KEY, &untyped);
        for token in [job, metastore, untyped] {
            assert_eq!(verify(KEY, &token, 100), Err(TokenError::Invalid));
        }
    }
}
