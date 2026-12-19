//! Keycloak's admin REST API (IdentityProviderAdmin port, ADR-016): one
//! Organization per account in the accounts realm, named and aliased by the
//! account name; members added by email; a new user gets the
//! execute-actions email (verify the email, set a password), so nobody but
//! the user ever sets or sees a password (identity.onboarding).
//!
//! The metastore authenticates as the confidential client `lake-metastore`
//! (client credentials; its service account holds realm-management
//! manage-users and manage-realm - Keycloak 26 guards the Organizations API
//! with manage-realm). An Organization with a linked identity provider
//! brokers the account's own IdP: invitations and removals leave it alone
//! (users arrive by SCIM from that IdP and sign in through it).

use std::time::{Duration, Instant};

use async_trait::async_trait;
use lake_kernel::application::{AppError, AppResult, DependencyUnavailable};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::ports::{IdentityProviderAdmin, Invitation};

/// Settings of the admin client (the secret is never printed).
#[derive(Clone)]
pub struct KeycloakSettings {
    /// Base URL, e.g. `http://localhost:8470` in dev.
    pub url: String,
    /// The accounts realm.
    pub realm: String,
    pub client_id: String,
    pub client_secret: String,
    /// The console client the invitation's "back to application" link uses.
    pub invite_client: String,
    /// Organization domain, `{account}` replaced by the account name.
    pub org_domain: String,
    /// Seconds the invitation link stays valid.
    pub invite_lifespan_secs: u64,
}

impl std::fmt::Debug for KeycloakSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeycloakSettings")
            .field("url", &self.url)
            .field("realm", &self.realm)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

pub struct KeycloakAdmin {
    http: reqwest::Client,
    s: KeycloakSettings,
    token: Mutex<Option<(String, Instant)>>,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

#[derive(Deserialize)]
struct Named {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    alias: Option<String>,
}

fn outage(what: &str, e: impl std::fmt::Display) -> AppError {
    DependencyUnavailable::error(format!("Keycloak {what}: {e}")).into()
}

async fn checked(r: Response, what: &str) -> AppResult<Response> {
    if r.status().is_success() {
        return Ok(r);
    }
    let status = r.status();
    Err(AppError::internal(format!(
        "Keycloak {what}: HTTP {status}"
    )))
}

impl KeycloakAdmin {
    pub fn new(s: KeycloakSettings) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(KeycloakAdmin {
            http,
            s,
            token: Mutex::new(None),
        })
    }

    fn admin(&self, path: &str) -> String {
        format!(
            "{}/admin/realms/{}{path}",
            self.s.url.trim_end_matches('/'),
            self.s.realm
        )
    }

    /// The service account's access token, reused until 30 s before expiry.
    async fn bearer(&self) -> AppResult<String> {
        let mut cached = self.token.lock().await;
        if let Some((t, until)) = cached.as_ref()
            && Instant::now() < *until
        {
            return Ok(t.clone());
        }
        let url = format!(
            "{}/realms/{}/protocol/openid-connect/token",
            self.s.url.trim_end_matches('/'),
            self.s.realm
        );
        let form = [
            ("grant_type", "client_credentials"),
            ("client_id", self.s.client_id.as_str()),
            ("client_secret", self.s.client_secret.as_str()),
        ];
        let r = self
            .http
            .post(url)
            .form(&form)
            .send()
            .await
            .map_err(|e| outage("token", e))?;
        let t: TokenAnswer = checked(r, "token")
            .await?
            .json()
            .await
            .map_err(|e| outage("token", e))?;
        let life = Duration::from_secs(t.expires_in.saturating_sub(30).max(10));
        *cached = Some((t.access_token.clone(), Instant::now() + life));
        Ok(t.access_token)
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        build: impl FnOnce(RequestBuilder) -> RequestBuilder,
    ) -> AppResult<Response> {
        let req = self
            .http
            .request(method, self.admin(path))
            .bearer_auth(self.bearer().await?);
        build(req).send().await.map_err(|e| outage(path, e))
    }

    async fn organization(&self, account: &str) -> AppResult<Option<String>> {
        let r = self
            .call(Method::GET, "/organizations", |b| {
                b.query(&[("search", account), ("exact", "true")])
            })
            .await?;
        let all: Vec<Named> = checked(r, "organizations")
            .await?
            .json()
            .await
            .map_err(|e| outage("organizations", e))?;
        Ok(all
            .into_iter()
            .find(|o| o.alias.as_deref() == Some(account) || o.name.as_deref() == Some(account))
            .map(|o| o.id))
    }

    async fn brokered(&self, org: &str) -> AppResult<bool> {
        let r = self
            .call(
                Method::GET,
                &format!("/organizations/{org}/identity-providers"),
                |b| b,
            )
            .await?;
        let linked: Vec<Value> = checked(r, "identity providers")
            .await?
            .json()
            .await
            .map_err(|e| outage("identity providers", e))?;
        Ok(!linked.is_empty())
    }

    async fn user_id(&self, email: &str) -> AppResult<Option<String>> {
        let r = self
            .call(Method::GET, "/users", |b| {
                b.query(&[("email", email), ("exact", "true")])
            })
            .await?;
        let all: Vec<Named> = checked(r, "users")
            .await?
            .json()
            .await
            .map_err(|e| outage("users", e))?;
        Ok(all.into_iter().next().map(|u| u.id))
    }

    /// The user of `email`, created when missing; true when created.
    async fn ensure_user(
        &self,
        email: &str,
        display_name: Option<&str>,
    ) -> AppResult<(String, bool)> {
        if let Some(id) = self.user_id(email).await? {
            return Ok((id, false));
        }
        let body = json!({
            "username": email, "email": email, "enabled": true, "emailVerified": false,
            "firstName": display_name.unwrap_or_default(),
        });
        let r = self.call(Method::POST, "/users", |b| b.json(&body)).await?;
        if r.status() != StatusCode::CONFLICT {
            checked(r, "create user").await?;
        }
        let id = self
            .user_id(email)
            .await?
            .ok_or_else(|| AppError::internal("Keycloak did not create the user"))?;
        Ok((id, true))
    }

    async fn send_actions(&self, user: &str) -> AppResult<()> {
        let lifespan = self.s.invite_lifespan_secs.to_string();
        let query = [
            ("client_id", self.s.invite_client.as_str()),
            ("lifespan", lifespan.as_str()),
        ];
        let actions = json!(["VERIFY_EMAIL", "UPDATE_PASSWORD"]);
        let r = self
            .call(
                Method::PUT,
                &format!("/users/{user}/execute-actions-email"),
                |b| b.query(&query).json(&actions),
            )
            .await?;
        checked(r, "invitation email").await.map(drop)
    }
}

#[async_trait]
impl IdentityProviderAdmin for KeycloakAdmin {
    fn enabled(&self) -> bool {
        true
    }

    async fn ensure_organization(&self, account: &str) -> AppResult<()> {
        if self.organization(account).await?.is_some() {
            return Ok(());
        }
        let domain = self.s.org_domain.replace("{account}", account);
        let body = json!({
            "name": account, "alias": account, "enabled": true,
            "domains": [{ "name": domain, "verified": false }],
        });
        let r = self
            .call(Method::POST, "/organizations", |b| b.json(&body))
            .await?;
        if r.status() == StatusCode::CONFLICT {
            return Ok(());
        }
        checked(r, "create organization").await.map(drop)
    }

    async fn invite(
        &self,
        account: &str,
        email: &str,
        display_name: Option<&str>,
    ) -> AppResult<Invitation> {
        self.ensure_organization(account).await?;
        let org = self
            .organization(account)
            .await?
            .ok_or_else(|| AppError::internal("the account's Organization vanished"))?;
        if self.brokered(&org).await? {
            return Ok(Invitation::Brokered);
        }
        let (user, created) = self.ensure_user(email, display_name).await?;
        let body = Value::String(user.clone());
        let r = self
            .call(
                Method::POST,
                &format!("/organizations/{org}/members"),
                |b| b.json(&body),
            )
            .await?;
        if r.status() != StatusCode::CONFLICT {
            checked(r, "add member").await?;
        }
        if !created {
            return Ok(Invitation::Member);
        }
        self.send_actions(&user).await?;
        Ok(Invitation::Sent)
    }

    async fn remove(&self, account: &str, email: &str) -> AppResult<()> {
        let Some(org) = self.organization(account).await? else {
            return Ok(());
        };
        if self.brokered(&org).await? {
            return Ok(());
        }
        let Some(user) = self.user_id(email).await? else {
            return Ok(());
        };
        let r = self
            .call(
                Method::DELETE,
                &format!("/organizations/{org}/members/{user}"),
                |b| b,
            )
            .await?;
        if r.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        checked(r, "remove member").await.map(drop)
    }
}
