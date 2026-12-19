//! ID-token claims (OpenID Connect Core 3.1.3.7) and their checks: issuer,
//! audience (with `azp` when there are several), expiry, not-before, issued
//! in the past, a subject. Group, role and scope claims are never read
//! (business-spec identity.group_claims: ignored).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{AuthError, normalize_email};

/// Clock skew tolerated between the identity provider and us, in seconds.
pub const LEEWAY_SECS: i64 = 60;

/// An issuer the token exchange accepts, with the client id its tokens
/// must be addressed to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedIssuer {
    pub issuer: String,
    pub audience: String,
}

/// `aud`: one string or an array.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn values(&self) -> Vec<&str> {
        match self {
            Audience::One(a) => vec![a.as_str()],
            Audience::Many(a) => a.iter().map(String::as_str).collect(),
        }
    }
}

/// `email_verified`: a boolean, or the string some providers send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Flag {
    Bool(bool),
    Text(String),
}

impl Flag {
    fn is_true(&self) -> bool {
        match self {
            Flag::Bool(b) => *b,
            Flag::Text(t) => t.eq_ignore_ascii_case("true"),
        }
    }
}

/// The claims of an ID token this crate reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdTokenClaims {
    pub iss: String,
    pub sub: String,
    pub aud: Audience,
    pub exp: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nbf: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iat: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub azp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_verified: Option<Flag>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amr: Option<Vec<String>>,
}

/// Who an ID token proves signed in, after every check passed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedIdentity {
    pub issuer: String,
    pub subject: String,
    /// Lower-cased; None when the token carries no usable email.
    pub email: Option<String>,
    pub email_verified: bool,
    /// The provider's user name (the staff realm's staff name).
    pub username: Option<String>,
    /// Authentication methods, passed into the platform token.
    pub amr: Vec<String>,
}

impl VerifiedIdentity {
    /// The email, only when the provider verified it.
    pub fn verified_email(&self) -> Option<&str> {
        self.email.as_deref().filter(|_| self.email_verified)
    }
}

impl IdTokenClaims {
    /// Check the claims against the issuer they must come from at `now`.
    pub fn check(
        self,
        trusted: &TrustedIssuer,
        now: DateTime<Utc>,
    ) -> Result<VerifiedIdentity, AuthError> {
        let now = now.timestamp();
        if self.iss != trusted.issuer {
            return Err(AuthError::UntrustedIssuer);
        }
        let aud = self.aud.values();
        if !aud.contains(&trusted.audience.as_str()) {
            return Err(AuthError::Claims(
                "the token is addressed to another client",
            ));
        }
        if aud.len() > 1 && self.azp.as_deref() != Some(trusted.audience.as_str()) {
            return Err(AuthError::Claims(
                "the token was issued to another client (azp)",
            ));
        }
        if self.exp <= now - LEEWAY_SECS {
            return Err(AuthError::Claims("the token has expired"));
        }
        if self.nbf.is_some_and(|nbf| nbf > now + LEEWAY_SECS) {
            return Err(AuthError::Claims("the token is not valid yet"));
        }
        if self.iat.is_some_and(|iat| iat > now + LEEWAY_SECS) {
            return Err(AuthError::Claims("the token is issued in the future"));
        }
        if self.sub.is_empty() || self.sub.len() > 255 {
            return Err(AuthError::Claims("the token has no valid subject"));
        }
        Ok(VerifiedIdentity {
            issuer: self.iss,
            subject: self.sub,
            email: self.email.as_deref().and_then(normalize_email),
            email_verified: self.email_verified.is_some_and(|f| f.is_true()),
            username: self.preferred_username,
            amr: self.amr.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trusted() -> TrustedIssuer {
        TrustedIssuer {
            issuer: "https://idp.example/realms/accounts".into(),
            audience: "lake-console".into(),
        }
    }

    fn claims(now: i64) -> IdTokenClaims {
        IdTokenClaims {
            iss: trusted().issuer,
            sub: "s-1".into(),
            aud: Audience::One("lake-console".into()),
            exp: now + 300,
            nbf: None,
            iat: Some(now),
            azp: None,
            email: Some("Ana@Acme.Example".into()),
            email_verified: Some(Flag::Bool(true)),
            preferred_username: None,
            amr: None,
        }
    }

    fn at(now: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(now, 0).unwrap()
    }

    #[test]
    fn a_valid_token_gives_its_identity() {
        let id = claims(1000).check(&trusted(), at(1000)).unwrap();
        assert_eq!(id.verified_email(), Some("ana@acme.example"));
        assert_eq!(id.subject, "s-1");
    }

    #[test]
    fn each_claim_rule_refuses() {
        let t = trusted();
        let cases: Vec<(IdTokenClaims, AuthError)> = vec![
            (
                IdTokenClaims {
                    iss: "https://evil".into(),
                    ..claims(1000)
                },
                AuthError::UntrustedIssuer,
            ),
            (
                IdTokenClaims {
                    aud: Audience::One("other".into()),
                    ..claims(1000)
                },
                AuthError::Claims("the token is addressed to another client"),
            ),
            (
                IdTokenClaims {
                    aud: Audience::Many(vec!["lake-console".into(), "x".into()]),
                    ..claims(1000)
                },
                AuthError::Claims("the token was issued to another client (azp)"),
            ),
            (
                IdTokenClaims {
                    exp: 900,
                    ..claims(1000)
                },
                AuthError::Claims("the token has expired"),
            ),
            (
                IdTokenClaims {
                    nbf: Some(2000),
                    ..claims(1000)
                },
                AuthError::Claims("the token is not valid yet"),
            ),
            (
                IdTokenClaims {
                    sub: String::new(),
                    ..claims(1000)
                },
                AuthError::Claims("the token has no valid subject"),
            ),
        ];
        for (c, want) in cases {
            assert_eq!(c.check(&t, at(1000)).unwrap_err(), want);
        }
    }

    #[test]
    fn an_unverified_or_string_flag_is_read_exactly() {
        let c = IdTokenClaims {
            email_verified: Some(Flag::Text("false".into())),
            ..claims(1000)
        };
        assert_eq!(
            c.check(&trusted(), at(1000)).unwrap().verified_email(),
            None
        );
        let c = IdTokenClaims {
            email_verified: Some(Flag::Text("true".into())),
            ..claims(1000)
        };
        assert!(c.check(&trusted(), at(1000)).unwrap().email_verified);
        let c = IdTokenClaims {
            email_verified: None,
            ..claims(1000)
        };
        assert!(!c.check(&trusted(), at(1000)).unwrap().email_verified);
    }
}
