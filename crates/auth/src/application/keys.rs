//! The JWKS cache in front of the KeyFetcher port, and ID-token
//! verification against it. A set is kept for KEYS_TTL_SECS; a token
//! naming a key the cached set lacks (the provider rotated) refetches at
//! most once per REFETCH_SECS, so unknown `kid`s cannot hammer the provider.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::Clock;

use crate::domain::AuthError;
use crate::domain::claims::{IdTokenClaims, TrustedIssuer, VerifiedIdentity};
use crate::domain::jwk::JwkSet;
use crate::domain::jws::Jws;
use crate::ports::KeyFetcher;

/// How long a fetched JWKS is used.
pub const KEYS_TTL_SECS: i64 = 600;
/// Shortest time between two fetches of one issuer's keys.
pub const REFETCH_SECS: i64 = 30;

#[derive(Clone)]
struct Entry {
    set: JwkSet,
    fetched_at: DateTime<Utc>,
}

/// Each trusted issuer's keys, fetched on first use.
pub struct JwksCache {
    fetcher: Arc<dyn KeyFetcher>,
    clock: Arc<dyn Clock>,
    entries: Mutex<HashMap<String, Entry>>,
}

impl JwksCache {
    pub fn new(fetcher: Arc<dyn KeyFetcher>, clock: Arc<dyn Clock>) -> Self {
        JwksCache {
            fetcher,
            clock,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn cached(&self, issuer: &str) -> Option<Entry> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(issuer)
            .cloned()
    }

    async fn fetch(&self, issuer: &str) -> AppResult<JwkSet> {
        let set = self.fetcher.jwks(issuer).await?;
        let entry = Entry {
            set: set.clone(),
            fetched_at: self.clock.now(),
        };
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(issuer.to_string(), entry);
        Ok(set)
    }

    /// The keys to check a token of `issuer` naming `kid` with.
    pub async fn keys(&self, issuer: &str, kid: Option<&str>) -> AppResult<JwkSet> {
        let now = self.clock.now();
        match self.cached(issuer) {
            Some(e) if now - e.fetched_at < Duration::seconds(KEYS_TTL_SECS) => {
                let rotated = kid.is_some() && !e.set.has(kid);
                if rotated && now - e.fetched_at >= Duration::seconds(REFETCH_SECS) {
                    return self.fetch(issuer).await;
                }
                Ok(e.set)
            }
            _ => self.fetch(issuer).await,
        }
    }
}

/// Verifies identity-provider ID tokens: signature with the issuer's keys,
/// then the claim rules (domain::claims).
pub struct IdTokenVerifier {
    cache: JwksCache,
    clock: Arc<dyn Clock>,
}

/// The `iss` of a token, read before its signature is checked only to pick
/// the trusted issuer whose keys check it.
#[derive(serde::Deserialize)]
struct IssuerOnly {
    iss: String,
}

impl IdTokenVerifier {
    pub fn new(fetcher: Arc<dyn KeyFetcher>, clock: Arc<dyn Clock>) -> Self {
        IdTokenVerifier {
            cache: JwksCache::new(fetcher, clock.clone()),
            clock,
        }
    }

    /// The identity `raw` proves, when it is signed by one of `trusted`
    /// and addressed to its client.
    pub async fn verify(
        &self,
        raw: &str,
        trusted: &[TrustedIssuer],
    ) -> AppResult<VerifiedIdentity> {
        let jws = Jws::parse(raw).map_err(AppError::from)?;
        let iss = jws.claims::<IssuerOnly>().map_err(AppError::from)?.iss;
        let issuer = trusted
            .iter()
            .find(|t| t.issuer == iss)
            .ok_or_else(|| AppError::from(AuthError::UntrustedIssuer))?;
        let keys = self
            .cache
            .keys(&issuer.issuer, jws.header.kid.as_deref())
            .await?;
        keys.verify(&jws).map_err(AppError::from)?;
        let claims: IdTokenClaims = jws.claims().map_err(AppError::from)?;
        claims
            .check(issuer, self.clock.now())
            .map_err(AppError::from)
    }
}
