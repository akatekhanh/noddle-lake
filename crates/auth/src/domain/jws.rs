//! Compact JWS (RFC 7515): `base64url(header) "." base64url(payload) "."
//! base64url(signature)`, base64url without padding. Parsing only splits
//! and decodes; nothing here trusts a token before its signature is
//! checked by a key (domain::jwk, application::signer).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::AuthError;

/// Longest token accepted, in bytes: far above any real ID token, far below
/// anything that would cost real work to decode.
pub const MAX_TOKEN_BYTES: usize = 16 * 1024;

/// The JOSE header fields this crate reads or writes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub alg: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typ: Option<String>,
}

/// A split, decoded compact JWS whose signature is not yet checked.
#[derive(Clone, Debug)]
pub struct Jws {
    pub header: Header,
    /// The payload bytes (JSON claims).
    pub payload: Vec<u8>,
    /// `base64url(header) "." base64url(payload)`, the bytes signed.
    pub signing_input: String,
    pub signature: Vec<u8>,
}

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn unb64(raw: &str) -> Result<Vec<u8>, AuthError> {
    URL_SAFE_NO_PAD
        .decode(raw)
        .map_err(|_| AuthError::Malformed("not base64url"))
}

/// Whether `raw` has the shape of a compact JWS (three non-empty segments
/// of base64url characters, a JSON object header). Used to tell a platform
/// token from the other bearer token kinds before verifying it.
pub fn looks_like_jws(raw: &str) -> bool {
    let parts: Vec<&str> = raw.split('.').collect();
    parts.len() == 3
        && parts[0].starts_with("eyJ")
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

impl Jws {
    pub fn parse(raw: &str) -> Result<Self, AuthError> {
        if raw.len() > MAX_TOKEN_BYTES {
            return Err(AuthError::Malformed("token too long"));
        }
        let mut parts = raw.split('.');
        let (Some(h), Some(p), Some(s), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(AuthError::Malformed("not a compact JWS"));
        };
        let header: Header = serde_json::from_slice(&unb64(h)?)
            .map_err(|_| AuthError::Malformed("header is not JSON"))?;
        Ok(Jws {
            header,
            payload: unb64(p)?,
            signing_input: format!("{h}.{p}"),
            signature: unb64(s)?,
        })
    }

    /// The payload as claims of type `C`.
    pub fn claims<C: DeserializeOwned>(&self) -> Result<C, AuthError> {
        serde_json::from_slice(&self.payload)
            .map_err(|_| AuthError::Malformed("claims are not valid"))
    }
}

/// `base64url(header) "." base64url(claims)`, ready to be signed.
pub fn signing_input<C: Serialize>(header: &Header, claims: &C) -> Result<String, AuthError> {
    let h = serde_json::to_vec(header).map_err(|_| AuthError::Malformed("header"))?;
    let c = serde_json::to_vec(claims).map_err(|_| AuthError::Malformed("claims"))?;
    Ok(format!("{}.{}", b64(&h), b64(&c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_compact_jws_and_rejects_other_shapes() {
        let header = Header {
            alg: "ES256".into(),
            kid: Some("k1".into()),
            typ: Some("JWT".into()),
        };
        let input = signing_input(&header, &serde_json::json!({"sub": "u"})).unwrap();
        let token = format!("{input}.{}", b64(b"sig"));
        assert!(looks_like_jws(&token));
        let jws = Jws::parse(&token).unwrap();
        assert_eq!(jws.header, header);
        assert_eq!(jws.signature, b"sig");
        assert_eq!(jws.signing_input, input);
        assert!(!looks_like_jws("dev:alice"));
        assert!(!looks_like_jws("eyJhbGciOiJ.e30"));
        assert!(!looks_like_jws("abc.def.ghi"));
        assert!(Jws::parse("a.b").is_err());
        assert!(Jws::parse(&"a".repeat(MAX_TOKEN_BYTES + 1)).is_err());
    }
}
