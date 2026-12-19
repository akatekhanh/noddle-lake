//! Platform token signing and verification (ES256 compact JWS, `kid` for
//! rotation; architecture.yaml web_app.auth.platform_token). Two key rings:
//! account tokens (LAKE_AUTH_SIGNING_KEY) and staff tokens
//! (LAKE_AUTH_STAFF_SIGNING_KEY). Each ring signs with its current key and
//! still verifies with its previous ones, so a rotation never cuts off a
//! token issued in the last 30 minutes.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::Clock;
use ring::rand::SystemRandom;
use ring::signature::{self, EcdsaKeyPair, KeyPair, UnparsedPublicKey};
use uuid::Uuid;

use crate::domain::AuthError;
use crate::domain::jws::{Header, Jws, b64, signing_input};
use crate::domain::platform::{MAX_LIFETIME_SECS, PlatformClaims, TOKEN_TYPE, TokenAudience};

/// An ES256 private key and its id.
pub struct SigningKey {
    kid: String,
    pair: EcdsaKeyPair,
}

/// A public key that still verifies (a previous key of a ring).
#[derive(Clone)]
struct VerifyKey {
    kid: String,
    public: Vec<u8>,
}

/// The key id of a public key: the first 16 base64url characters of its
/// SHA-256 (stable across restarts, different for every key).
fn key_id(public: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, public);
    b64(digest.as_ref()).chars().take(16).collect()
}

/// PKCS#8 DER from a PEM block or base64 (standard or URL-safe) text.
fn der(raw: &str) -> Result<Vec<u8>, AuthError> {
    let body: String = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("-----"))
        .collect();
    STANDARD
        .decode(body.trim_end_matches('='))
        .or_else(|_| STANDARD.decode(&body))
        .or_else(|_| URL_SAFE_NO_PAD.decode(body.trim_end_matches('=')))
        .map_err(|_| AuthError::Malformed("signing key is not base64 or PEM"))
}

impl SigningKey {
    /// A key from PKCS#8 (base64 DER or PEM): an EC P-256 private key with
    /// its public key embedded (openssl and ring both write that form).
    pub fn parse(raw: &str) -> Result<Self, AuthError> {
        let der = der(raw)?;
        let pair = EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &der,
            &SystemRandom::new(),
        )
        .map_err(|_| AuthError::Malformed("signing key is not a PKCS#8 P-256 key"))?;
        Ok(SigningKey {
            kid: key_id(pair.public_key().as_ref()),
            pair,
        })
    }

    /// A fresh key as base64 PKCS#8 (dev bootstrap, tests).
    pub fn generate() -> Result<String, AuthError> {
        let doc = EcdsaKeyPair::generate_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &SystemRandom::new(),
        )
        .map_err(|_| AuthError::Malformed("key generation failed"))?;
        Ok(STANDARD.encode(doc.as_ref()))
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    fn public(&self) -> VerifyKey {
        VerifyKey {
            kid: self.kid.clone(),
            public: self.pair.public_key().as_ref().to_vec(),
        }
    }
}

/// The keys of one audience: the current one signs, all verify.
pub struct KeyRing {
    current: SigningKey,
    verify: Vec<VerifyKey>,
}

impl KeyRing {
    /// `current` signs; `previous` (rotated-out keys) only verify.
    pub fn new(current: SigningKey, previous: Vec<SigningKey>) -> Self {
        let mut verify = vec![current.public()];
        verify.extend(previous.iter().map(SigningKey::public));
        KeyRing { current, verify }
    }
}

/// Signs and verifies platform tokens.
pub struct PlatformTokens {
    issuer: String,
    ttl_secs: i64,
    account: KeyRing,
    staff: Option<KeyRing>,
    clock: Arc<dyn Clock>,
}

/// What a new platform token is for.
pub struct Subject {
    pub audience: TokenAudience,
    pub sub: String,
    pub acct: Option<Uuid>,
    pub ws: Option<Uuid>,
    pub amr: Vec<String>,
}

impl PlatformTokens {
    /// `ttl_secs` is capped at MAX_LIFETIME_SECS; without a staff ring no
    /// staff token is signed or accepted.
    pub fn new(
        issuer: String,
        ttl_secs: i64,
        account: KeyRing,
        staff: Option<KeyRing>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        PlatformTokens {
            issuer,
            ttl_secs: ttl_secs.clamp(60, MAX_LIFETIME_SECS),
            account,
            staff,
            clock,
        }
    }

    pub fn ttl_secs(&self) -> i64 {
        self.ttl_secs
    }

    pub fn signs_staff_tokens(&self) -> bool {
        self.staff.is_some()
    }

    fn ring(&self, audience: TokenAudience) -> AppResult<&KeyRing> {
        match audience {
            TokenAudience::Account => Ok(&self.account),
            TokenAudience::Staff => self
                .staff
                .as_ref()
                .ok_or_else(|| AppError::Unauthenticated("staff sign-in is not configured".into())),
        }
    }

    /// A signed token for `subject`, with its claims.
    pub fn sign(&self, subject: Subject) -> AppResult<(String, PlatformClaims)> {
        let ring = self.ring(subject.audience)?;
        let now = self.clock.now().timestamp();
        let claims = PlatformClaims {
            iss: self.issuer.clone(),
            aud: subject.audience.as_str().to_string(),
            sub: subject.sub,
            acct: subject.acct,
            ws: subject.ws,
            amr: subject.amr,
            jti: Uuid::new_v4().to_string(),
            iat: now,
            exp: now + self.ttl_secs,
        };
        let header = Header {
            alg: "ES256".into(),
            kid: Some(ring.current.kid.clone()),
            typ: Some(TOKEN_TYPE.into()),
        };
        let input = signing_input(&header, &claims).map_err(AppError::from)?;
        let sig = ring
            .current
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .map_err(|_| AppError::internal("platform token signing failed"))?;
        Ok((format!("{input}.{}", b64(sig.as_ref())), claims))
    }

    /// The claims of a valid token of `audience`: its key, signature,
    /// issuer, audience and lifetime all check.
    pub fn verify(&self, audience: TokenAudience, raw: &str) -> AppResult<PlatformClaims> {
        self.check(audience, raw).map_err(AppError::from)
    }

    fn check(&self, audience: TokenAudience, raw: &str) -> Result<PlatformClaims, AuthError> {
        let ring = self.ring(audience).map_err(|_| AuthError::UnknownKey)?;
        let jws = Jws::parse(raw)?;
        if jws.header.alg != "ES256" {
            return Err(AuthError::Malformed("platform tokens are ES256"));
        }
        let key = ring
            .verify
            .iter()
            .find(|k| jws.header.kid.as_deref() == Some(k.kid.as_str()))
            .ok_or(AuthError::UnknownKey)?;
        UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, &key.public)
            .verify(jws.signing_input.as_bytes(), &jws.signature)
            .map_err(|_| AuthError::Signature)?;
        let claims: PlatformClaims = jws.claims()?;
        let now = self.clock.now().timestamp();
        if claims.iss != self.issuer {
            return Err(AuthError::Claims("issued by another platform"));
        }
        if claims.aud != audience.as_str() {
            return Err(AuthError::Claims("addressed to another audience"));
        }
        if claims.exp <= now {
            return Err(AuthError::Claims("the platform token has expired"));
        }
        if claims.iat > now + 60 || claims.exp - claims.iat > MAX_LIFETIME_SECS {
            return Err(AuthError::Claims(
                "the platform token's lifetime is not valid",
            ));
        }
        let scoped = claims.acct.is_some() && claims.ws.is_some();
        if scoped != (audience == TokenAudience::Account) {
            return Err(AuthError::Claims("the platform token's scope is not valid"));
        }
        Ok(claims)
    }
}
