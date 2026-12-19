//! Sign-in adapters (ADR-016): their settings from the environment, the
//! OIDC key fetch, Keycloak's admin API, and the wiring into AuthPorts.
//!
//! Settings (none printed; keys never logged):
//!   LAKE_AUTH_SIGNING_KEY              account platform tokens: ES256 PKCS#8
//!                                      (base64 DER or PEM); unset = no
//!                                      sign-in (dev tokens only)
//!   LAKE_AUTH_SIGNING_KEY_PREVIOUS     rotated-out keys, comma-separated,
//!                                      verify only
//!   LAKE_AUTH_STAFF_SIGNING_KEY[_PREVIOUS]  the same for staff tokens
//!   LAKE_AUTH_ISSUER                   platform tokens' iss (default
//!                                      LAKE_PUBLIC_URL)
//!   LAKE_AUTH_TOKEN_TTL_SECS           platform token lifetime, <= 1800
//!   LAKE_AUTH_OIDC_ISSUER, LAKE_AUTH_OIDC_CLIENT_ID
//!                                      the accounts realm and its console
//!                                      client (default lake-console)
//!   LAKE_AUTH_STAFF_OIDC_ISSUER, LAKE_AUTH_STAFF_OIDC_CLIENT_ID
//!                                      the staff realm (default client
//!                                      lake-platform-console)
//!   LAKE_KEYCLOAK_URL, LAKE_KEYCLOAK_REALM (accounts),
//!   LAKE_KEYCLOAK_ADMIN_CLIENT_ID (lake-metastore),
//!   LAKE_KEYCLOAK_ADMIN_CLIENT_SECRET  the admin API; unset = no
//!                                      Organization sync
//!   LAKE_KEYCLOAK_ORG_DOMAIN           Organization domain template
//!                                      (default `{account}.lake.example`)

pub mod keycloak;
pub mod oidc;

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use lake_auth::application::{IdTokenVerifier, KeyRing, PlatformTokens, SigningKey, TokenExchange};
use lake_auth::domain::claims::TrustedIssuer;
use lake_kernel::ports::Clock;

use crate::application::signin::AuthPorts;
use crate::ports::{IdentityProviderAdmin, NoIdentityProvider, SignInIndex};
use keycloak::{KeycloakAdmin, KeycloakSettings};
use oidc::HttpKeyFetcher;

/// Sign-in settings (Debug shows no key or secret).
#[derive(Clone, Default)]
pub struct AuthConfig {
    pub signing_key: Option<String>,
    pub previous_keys: Vec<String>,
    pub staff_signing_key: Option<String>,
    pub staff_previous_keys: Vec<String>,
    pub issuer: String,
    pub ttl_secs: i64,
    pub accounts: Option<TrustedIssuer>,
    pub staff: Option<TrustedIssuer>,
    pub keycloak: Option<KeycloakSettings>,
}

impl std::fmt::Debug for AuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthConfig")
            .field("signs_tokens", &self.signing_key.is_some())
            .field("signs_staff_tokens", &self.staff_signing_key.is_some())
            .field("issuer", &self.issuer)
            .field("accounts", &self.accounts)
            .field("staff", &self.staff)
            .field("keycloak", &self.keycloak)
            .finish()
    }
}

fn opt(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn keys(name: &str) -> Vec<String> {
    opt(name)
        .map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

fn issuer(var: &str, client_var: &str, default_client: &str) -> Option<TrustedIssuer> {
    opt(var).map(|issuer| TrustedIssuer {
        issuer: issuer.trim_end_matches('/').to_string(),
        audience: opt(client_var).unwrap_or_else(|| default_client.to_string()),
    })
}

fn keycloak_from_env() -> Option<KeycloakSettings> {
    let (url, client_secret) = (
        opt("LAKE_KEYCLOAK_URL")?,
        opt("LAKE_KEYCLOAK_ADMIN_CLIENT_SECRET")?,
    );
    Some(KeycloakSettings {
        url,
        realm: opt("LAKE_KEYCLOAK_REALM").unwrap_or_else(|| "accounts".into()),
        client_id: opt("LAKE_KEYCLOAK_ADMIN_CLIENT_ID").unwrap_or_else(|| "lake-metastore".into()),
        client_secret,
        invite_client: opt("LAKE_AUTH_OIDC_CLIENT_ID").unwrap_or_else(|| "lake-console".into()),
        org_domain: opt("LAKE_KEYCLOAK_ORG_DOMAIN")
            .unwrap_or_else(|| "{account}.lake.example".into()),
        invite_lifespan_secs: 7 * 24 * 3600,
    })
}

impl AuthConfig {
    /// From the environment; `public_url` is the default issuer.
    pub fn from_env(public_url: &str) -> Result<Self> {
        let ttl_secs = opt("LAKE_AUTH_TOKEN_TTL_SECS")
            .map(|v| v.parse::<i64>())
            .transpose()
            .context("LAKE_AUTH_TOKEN_TTL_SECS")?
            .unwrap_or(1800);
        Ok(AuthConfig {
            signing_key: opt("LAKE_AUTH_SIGNING_KEY"),
            previous_keys: keys("LAKE_AUTH_SIGNING_KEY_PREVIOUS"),
            staff_signing_key: opt("LAKE_AUTH_STAFF_SIGNING_KEY"),
            staff_previous_keys: keys("LAKE_AUTH_STAFF_SIGNING_KEY_PREVIOUS"),
            issuer: opt("LAKE_AUTH_ISSUER").unwrap_or_else(|| public_url.to_string()),
            ttl_secs,
            accounts: issuer(
                "LAKE_AUTH_OIDC_ISSUER",
                "LAKE_AUTH_OIDC_CLIENT_ID",
                "lake-console",
            ),
            staff: issuer(
                "LAKE_AUTH_STAFF_OIDC_ISSUER",
                "LAKE_AUTH_STAFF_OIDC_CLIENT_ID",
                "lake-platform-console",
            ),
            keycloak: keycloak_from_env(),
        })
    }

    /// Whether this process signs and accepts platform tokens.
    pub fn signs_tokens(&self) -> bool {
        self.signing_key.is_some()
    }

    /// Startup rules: what is wrong, never a key.
    pub fn validate(&self) -> Result<()> {
        if !(60..=1800).contains(&self.ttl_secs) {
            bail!(
                "LAKE_AUTH_TOKEN_TTL_SECS must be 60..=1800 (platform tokens live at most 30 minutes)"
            );
        }
        let Some(account) = &self.signing_key else {
            if self.staff_signing_key.is_some() || self.accounts.is_some() {
                bail!(
                    "sign-in needs LAKE_AUTH_SIGNING_KEY (an ES256 PKCS#8 key; dev/bootstrap.sh --write)"
                );
            }
            return Ok(());
        };
        if self.accounts.is_none() {
            bail!(
                "LAKE_AUTH_SIGNING_KEY is set: set LAKE_AUTH_OIDC_ISSUER (the accounts realm) too"
            );
        }
        if self.staff_signing_key.as_deref() == Some(account.as_str()) {
            bail!("LAKE_AUTH_STAFF_SIGNING_KEY must differ from LAKE_AUTH_SIGNING_KEY");
        }
        if self.staff.is_some() != self.staff_signing_key.is_some() {
            bail!(
                "set LAKE_AUTH_STAFF_OIDC_ISSUER and LAKE_AUTH_STAFF_SIGNING_KEY together, or neither"
            );
        }
        self.rings().map(drop)
    }

    fn rings(&self) -> Result<Option<(KeyRing, Option<KeyRing>)>> {
        let ring = |current: &str, previous: &[String], var: &str| -> Result<KeyRing> {
            let parse = |k: &str| SigningKey::parse(k).map_err(|e| anyhow::anyhow!("{var}: {e}"));
            let old = previous
                .iter()
                .map(|k| parse(k))
                .collect::<Result<Vec<_>>>()?;
            Ok(KeyRing::new(parse(current)?, old))
        };
        let Some(account) = &self.signing_key else {
            return Ok(None);
        };
        let account = ring(account, &self.previous_keys, "LAKE_AUTH_SIGNING_KEY")?;
        let staff = self
            .staff_signing_key
            .as_deref()
            .map(|k| ring(k, &self.staff_previous_keys, "LAKE_AUTH_STAFF_SIGNING_KEY"))
            .transpose()?;
        Ok(Some((account, staff)))
    }
}

/// The sign-in ports: the exchange when a signing key is set, Keycloak's
/// admin API when its client secret is set.
pub fn auth_ports(
    cfg: &AuthConfig,
    clock: Arc<dyn Clock>,
    index: Arc<dyn SignInIndex>,
) -> Result<AuthPorts> {
    let exchange = match cfg.rings()? {
        None => None,
        Some((account, staff)) => {
            let tokens = PlatformTokens::new(
                cfg.issuer.clone(),
                cfg.ttl_secs,
                account,
                staff,
                clock.clone(),
            );
            let verifier = IdTokenVerifier::new(Arc::new(HttpKeyFetcher::new()?), clock);
            Some(Arc::new(TokenExchange::new(
                verifier,
                tokens,
                cfg.staff.clone(),
            )))
        }
    };
    let idp: Arc<dyn IdentityProviderAdmin> = match &cfg.keycloak {
        Some(k) => Arc::new(KeycloakAdmin::new(k.clone())?),
        None => Arc::new(NoIdentityProvider),
    };
    Ok(AuthPorts {
        exchange,
        trusted: cfg.accounts.iter().cloned().collect(),
        idp,
        index,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signing_key_needs_its_issuer_and_distinct_staff_key() {
        let key = SigningKey::generate().unwrap();
        let mut c = AuthConfig {
            signing_key: Some(key.clone()),
            ttl_secs: 1800,
            ..AuthConfig::default()
        };
        assert!(c.validate().is_err(), "no OIDC issuer");
        c.accounts = Some(TrustedIssuer {
            issuer: "http://idp.test/realms/accounts".into(),
            audience: "lake-console".into(),
        });
        assert!(c.validate().is_ok());
        c.staff_signing_key = Some(key);
        assert!(c.validate().is_err(), "same key for staff");
        c.staff_signing_key = Some("not a key".into());
        c.staff = c.accounts.clone();
        assert!(c.validate().is_err(), "unparsable key");
        c.ttl_secs = 3600;
        assert!(c.validate().is_err());
        assert!(
            AuthConfig {
                ttl_secs: 1800,
                ..AuthConfig::default()
            }
            .validate()
            .is_ok()
        );
        assert!(
            !format!("{c:?}").contains("not a key"),
            "Debug shows no key"
        );
    }
}
