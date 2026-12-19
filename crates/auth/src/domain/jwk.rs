//! JSON Web Keys (RFC 7517) of an identity provider and the two signature
//! algorithms accepted from one: RS256 (Keycloak's default) and ES256.
//! `none`, HMAC and every other algorithm are refused, so a token can never
//! choose a weaker check than its key allows.

use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use super::AuthError;
use super::jws::{Jws, unb64};

/// One key of a JWKS document; unknown members are ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jwk {
    pub kty: String,
    #[serde(default)]
    pub kid: Option<String>,
    #[serde(default)]
    pub alg: Option<String>,
    #[serde(default, rename = "use")]
    pub use_: Option<String>,
    #[serde(default)]
    pub n: Option<String>,
    #[serde(default)]
    pub e: Option<String>,
    #[serde(default)]
    pub crv: Option<String>,
    #[serde(default)]
    pub x: Option<String>,
    #[serde(default)]
    pub y: Option<String>,
}

/// A JWKS document (`{"keys": [...]}`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JwkSet {
    #[serde(default)]
    pub keys: Vec<Jwk>,
}

/// The signature algorithms accepted from an identity provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alg {
    Rs256,
    Es256,
}

impl Alg {
    pub fn parse(raw: &str) -> Result<Self, AuthError> {
        match raw {
            "RS256" => Ok(Alg::Rs256),
            "ES256" => Ok(Alg::Es256),
            _ => Err(AuthError::Malformed("unsupported signature algorithm")),
        }
    }

    fn kty(self) -> &'static str {
        match self {
            Alg::Rs256 => "RSA",
            Alg::Es256 => "EC",
        }
    }
}

fn strip_zeros(bytes: &[u8]) -> &[u8] {
    let first = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len());
    &bytes[first..]
}

impl Jwk {
    /// Whether this key may check a signature of `alg` (signing use only).
    pub fn fits(&self, alg: Alg) -> bool {
        self.kty == alg.kty()
            && self.use_.as_deref().is_none_or(|u| u == "sig")
            && self.alg.as_deref().is_none_or(|a| Alg::parse(a) == Ok(alg))
            && (alg != Alg::Es256 || self.crv.as_deref() == Some("P-256"))
    }

    /// Check `signature` over `message` with this key.
    pub fn verify(&self, alg: Alg, message: &[u8], sig: &[u8]) -> Result<(), AuthError> {
        if !self.fits(alg) {
            return Err(AuthError::UnknownKey);
        }
        let field = |v: &Option<String>| -> Result<Vec<u8>, AuthError> {
            unb64(v.as_deref().ok_or(AuthError::Malformed("incomplete key"))?)
        };
        match alg {
            Alg::Rs256 => {
                let (n, e) = (field(&self.n)?, field(&self.e)?);
                RsaPublicKeyComponents {
                    n: strip_zeros(&n),
                    e: strip_zeros(&e),
                }
                .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message, sig)
                .map_err(|_| AuthError::Signature)
            }
            Alg::Es256 => {
                let (x, y) = (field(&self.x)?, field(&self.y)?);
                if x.len() != 32 || y.len() != 32 {
                    return Err(AuthError::Malformed("P-256 coordinates are 32 bytes"));
                }
                let mut point = Vec::with_capacity(65);
                point.push(4);
                point.extend_from_slice(&x);
                point.extend_from_slice(&y);
                UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                    .verify(message, sig)
                    .map_err(|_| AuthError::Signature)
            }
        }
    }
}

impl JwkSet {
    /// The key a token names (`kid`), or the only fitting key when the
    /// token names none.
    pub fn find(&self, kid: Option<&str>, alg: Alg) -> Option<&Jwk> {
        let mut fitting = self.keys.iter().filter(|k| k.fits(alg));
        match kid {
            Some(kid) => fitting.find(|k| k.kid.as_deref() == Some(kid)),
            None => {
                let first = fitting.next();
                fitting.next().is_none().then_some(first).flatten()
            }
        }
    }

    /// Whether this set holds the key `kid` (any algorithm).
    pub fn has(&self, kid: Option<&str>) -> bool {
        kid.is_some_and(|kid| self.keys.iter().any(|k| k.kid.as_deref() == Some(kid)))
    }

    /// Check a token's signature with the key it names.
    pub fn verify(&self, jws: &Jws) -> Result<(), AuthError> {
        let alg = Alg::parse(&jws.header.alg)?;
        let key = self
            .find(jws.header.kid.as_deref(), alg)
            .ok_or(AuthError::UnknownKey)?;
        key.verify(alg, jws.signing_input.as_bytes(), &jws.signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_none_hmac_and_keys_of_another_type() {
        assert!(Alg::parse("none").is_err());
        assert!(Alg::parse("HS256").is_err());
        let rsa = Jwk {
            kty: "RSA".into(),
            kid: Some("r".into()),
            ..Jwk::default()
        };
        assert!(rsa.fits(Alg::Rs256));
        assert!(!rsa.fits(Alg::Es256));
        let enc = Jwk {
            use_: Some("enc".into()),
            ..rsa.clone()
        };
        assert!(!enc.fits(Alg::Rs256));
        let set = JwkSet {
            keys: vec![
                rsa.clone(),
                Jwk {
                    kid: Some("s".into()),
                    ..rsa
                },
            ],
        };
        assert!(set.find(Some("s"), Alg::Rs256).is_some());
        assert!(
            set.find(None, Alg::Rs256).is_none(),
            "ambiguous without kid"
        );
        assert!(set.find(Some("x"), Alg::Rs256).is_none());
    }
}
