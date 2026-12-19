//! OIDC discovery and the JWKS fetch (lake-auth's KeyFetcher port):
//! `{issuer}/.well-known/openid-configuration`, its `issuer` must equal the
//! one asked for, then its `jwks_uri`. lake-auth caches the result.

use std::time::Duration;

use async_trait::async_trait;
use lake_auth::domain::jwk::JwkSet;
use lake_auth::ports::KeyFetcher;
use lake_kernel::application::{AppError, AppResult, DependencyUnavailable};
use serde::Deserialize;

pub struct HttpKeyFetcher {
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
}

fn outage(what: &str, e: impl std::fmt::Display) -> AppError {
    DependencyUnavailable::error(format!("identity provider {what}: {e}")).into()
}

impl HttpKeyFetcher {
    pub fn new() -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()?;
        Ok(HttpKeyFetcher { http })
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, url: &str, what: &str) -> AppResult<T> {
        let r = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| outage(what, e))?;
        if !r.status().is_success() {
            return Err(outage(what, r.status()));
        }
        r.json().await.map_err(|e| outage(what, e))
    }
}

#[async_trait]
impl KeyFetcher for HttpKeyFetcher {
    async fn jwks(&self, issuer: &str) -> AppResult<JwkSet> {
        let base = issuer.trim_end_matches('/');
        let url = format!("{base}/.well-known/openid-configuration");
        let d: Discovery = self.get(&url, "discovery").await?;
        if d.issuer.trim_end_matches('/') != base {
            return Err(AppError::internal(
                "the identity provider's discovery document names another issuer",
            ));
        }
        self.get(&d.jwks_uri, "keys").await
    }
}
