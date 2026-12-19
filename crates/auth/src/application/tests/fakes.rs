//! In-memory fakes of the ports: an identity provider (ES256 keys, signed
//! ID tokens, a counting JWKS endpoint), a directory and a settable clock.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::Clock;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::domain::claims::TrustedIssuer;
use crate::domain::exchange::DirectoryUser;
use crate::domain::jwk::{Jwk, JwkSet};
use crate::domain::jws::{Header, b64, signing_input};
use crate::ports::{AccountRef, Binding, ExchangeDirectory, KeyFetcher};

pub const ISSUER: &str = "https://idp.test/realms/accounts";
pub const STAFF_ISSUER: &str = "https://idp.test/realms/staff";
pub const CLIENT: &str = "lake-console";
pub const STAFF_CLIENT: &str = "lake-platform-console";

pub struct TestClock(pub Mutex<DateTime<Utc>>);

impl TestClock {
    pub fn at(secs: i64) -> Self {
        TestClock(Mutex::new(DateTime::from_timestamp(secs, 0).unwrap()))
    }

    pub fn advance(&self, secs: i64) {
        let mut t = self.0.lock().unwrap();
        *t += chrono::Duration::seconds(secs);
    }
}

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

/// One signing key of a fake identity provider.
pub struct IdpKey {
    pub kid: String,
    pair: EcdsaKeyPair,
}

impl IdpKey {
    pub fn new(kid: &str) -> Self {
        let rng = SystemRandom::new();
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, doc.as_ref(), &rng).unwrap();
        IdpKey {
            kid: kid.into(),
            pair,
        }
    }

    pub fn jwk(&self) -> Jwk {
        let p = self.pair.public_key().as_ref();
        Jwk {
            kty: "EC".into(),
            kid: Some(self.kid.clone()),
            alg: Some("ES256".into()),
            use_: Some("sig".into()),
            crv: Some("P-256".into()),
            x: Some(b64(&p[1..33])),
            y: Some(b64(&p[33..65])),
            ..Jwk::default()
        }
    }

    pub fn sign(&self, claims: &Value) -> String {
        let header = Header {
            alg: "ES256".into(),
            kid: Some(self.kid.clone()),
            typ: Some("JWT".into()),
        };
        let input = signing_input(&header, claims).unwrap();
        let sig = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .unwrap();
        format!("{input}.{}", b64(sig.as_ref()))
    }
}

/// ID-token claims of `email` at `now`, from `iss`.
pub fn id_claims(iss: &str, sub: &str, email: &str, verified: bool, now: i64) -> Value {
    let aud = if iss == STAFF_ISSUER {
        STAFF_CLIENT
    } else {
        CLIENT
    };
    json!({
        "iss": iss, "sub": sub, "aud": aud, "exp": now + 300, "iat": now,
        "email": email, "email_verified": verified,
        "preferred_username": email.split('@').next().unwrap_or_default(),
        "groups": ["admins"], "realm_access": {"roles": ["admin"]}
    })
}

/// The provider's JWKS per issuer; counts fetches.
#[derive(Default)]
pub struct FakeFetcher {
    pub sets: Mutex<BTreeMap<String, JwkSet>>,
    pub fetches: AtomicUsize,
}

impl FakeFetcher {
    pub fn publish(&self, issuer: &str, keys: &[&IdpKey]) {
        let set = JwkSet {
            keys: keys.iter().map(|k| k.jwk()).collect(),
        };
        self.sets.lock().unwrap().insert(issuer.into(), set);
    }
}

#[async_trait]
impl KeyFetcher for FakeFetcher {
    async fn jwks(&self, issuer: &str) -> AppResult<JwkSet> {
        self.fetches.fetch_add(1, Ordering::SeqCst);
        self.sets
            .lock()
            .unwrap()
            .get(issuer)
            .cloned()
            .ok_or_else(|| AppError::internal("unknown issuer"))
    }
}

/// One account of the fake directory.
#[derive(Default)]
pub struct FakeAccount {
    pub users: Vec<(DirectoryUser, String)>,
    pub bindings: Vec<(Uuid, String, String)>,
    pub workspaces: BTreeMap<String, Uuid>,
    pub default_ws: Uuid,
    /// (user, workspace) pairs that are members.
    pub members: BTreeSet<(Uuid, Uuid)>,
    pub suspended: bool,
    /// Users allowed while suspended (billing suspension, account admins).
    pub while_suspended: BTreeSet<Uuid>,
}

#[derive(Default)]
pub struct FakeDirectory {
    pub accounts: Mutex<BTreeMap<String, (Uuid, FakeAccount)>>,
    pub staff: Vec<String>,
}

impl FakeDirectory {
    fn with<T>(&self, id: Uuid, f: impl FnOnce(&mut FakeAccount) -> T) -> Option<T> {
        let mut all = self.accounts.lock().unwrap();
        all.values_mut().find(|(i, _)| *i == id).map(|(_, a)| f(a))
    }

    fn reference(name: &str, id: Uuid, a: &FakeAccount) -> AccountRef {
        AccountRef {
            id,
            name: name.into(),
            deployment_mode: "saas".into(),
            serves_calls: !a.suspended,
        }
    }
}

#[async_trait]
impl ExchangeDirectory for FakeDirectory {
    async fn account(&self, name: &str) -> AppResult<Option<AccountRef>> {
        let all = self.accounts.lock().unwrap();
        Ok(all.get(name).map(|(id, a)| Self::reference(name, *id, a)))
    }

    async fn account_by_id(&self, id: Uuid) -> AppResult<Option<AccountRef>> {
        let all = self.accounts.lock().unwrap();
        Ok(all
            .iter()
            .find(|(_, (i, _))| *i == id)
            .map(|(n, (i, a))| Self::reference(n, *i, a)))
    }

    async fn trusted_issuers(
        &self,
        _account: Option<&AccountRef>,
    ) -> AppResult<Vec<TrustedIssuer>> {
        Ok(vec![TrustedIssuer {
            issuer: ISSUER.into(),
            audience: CLIENT.into(),
        }])
    }

    async fn bound_user(
        &self,
        account: Uuid,
        issuer: &str,
        subject: &str,
    ) -> AppResult<Option<DirectoryUser>> {
        Ok(self
            .with(account, |a| {
                let (user, _, _) = a
                    .bindings
                    .iter()
                    .find(|(_, i, s)| i == issuer && s == subject)?;
                a.users
                    .iter()
                    .find(|(u, _)| u.id == *user)
                    .map(|(u, _)| u.clone())
            })
            .flatten())
    }

    async fn users_by_email(&self, account: Uuid, email: &str) -> AppResult<Vec<DirectoryUser>> {
        Ok(self
            .with(account, |a| {
                a.users
                    .iter()
                    .filter(|(_, e)| e == email)
                    .map(|(u, _)| u.clone())
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn subject_of(
        &self,
        account: Uuid,
        user: Uuid,
        issuer: &str,
    ) -> AppResult<Option<String>> {
        Ok(self
            .with(account, |a| {
                a.bindings
                    .iter()
                    .find(|(u, i, _)| *u == user && i == issuer)
                    .map(|(_, _, s)| s.clone())
            })
            .flatten())
    }

    async fn user(&self, account: Uuid, id: Uuid) -> AppResult<Option<DirectoryUser>> {
        Ok(self
            .with(account, |a| {
                a.users
                    .iter()
                    .find(|(u, _)| u.id == id)
                    .map(|(u, _)| u.clone())
            })
            .flatten())
    }

    async fn bind(&self, account: Uuid, b: &Binding) -> AppResult<()> {
        self.with(account, |a| {
            let taken = a.bindings.iter().any(|(u, i, s)| {
                (i == &b.issuer && s == &b.subject) || (*u == b.user && i == &b.issuer)
            });
            if taken {
                return Err(AppError::AlreadyExists("bound".into()));
            }
            a.bindings
                .push((b.user, b.issuer.clone(), b.subject.clone()));
            Ok(())
        })
        .unwrap_or_else(|| Err(AppError::internal("no account")))
    }

    async fn workspace(&self, account: &AccountRef, name: Option<&str>) -> AppResult<Option<Uuid>> {
        Ok(self
            .with(account.id, |a| match name {
                None => Some(a.default_ws),
                Some(n) => a.workspaces.get(n).copied(),
            })
            .flatten())
    }

    async fn may_enter(
        &self,
        account: &AccountRef,
        user: &DirectoryUser,
        ws: Uuid,
    ) -> AppResult<bool> {
        Ok(self
            .with(account.id, |a| {
                ws == a.default_ws || a.members.contains(&(user.id, ws))
            })
            .unwrap_or(false))
    }

    async fn may_use_while_suspended(
        &self,
        account: &AccountRef,
        user: &DirectoryUser,
        _ws: Uuid,
    ) -> AppResult<bool> {
        Ok(self
            .with(account.id, |a| a.while_suspended.contains(&user.id))
            .unwrap_or(false))
    }

    async fn accounts_with_email(&self, email: &str) -> AppResult<Vec<AccountRef>> {
        let all = self.accounts.lock().unwrap();
        Ok(all
            .iter()
            .filter(|(_, (_, a))| a.users.iter().any(|(u, e)| e == email && u.active))
            .map(|(n, (i, a))| Self::reference(n, *i, a))
            .collect())
    }

    fn is_staff(&self, name: &str) -> bool {
        self.staff.iter().any(|s| s == name)
    }
}
