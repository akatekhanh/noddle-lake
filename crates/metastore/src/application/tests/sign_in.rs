//! Sign-in over the metastore's own directory (ADR-016): lake-auth's
//! exchange with CoreDirectory - users by email, subject bindings that
//! survive the unit of work, workspaces, deactivation, the account picker,
//! staff tokens - and the identity provider kept in step with the
//! directory (business-spec identity.onboarding). lake-auth's own tests
//! cover the claim and signature rules.

use std::sync::Arc;

use async_trait::async_trait;
use lake_auth::application::{
    ExchangeRequest, IdTokenVerifier, Issued, KeyRing, PlatformTokens, SigningKey, SubjectToken,
    TokenExchange,
};
use lake_auth::domain::claims::TrustedIssuer;
use lake_auth::domain::jwk::{Jwk, JwkSet};
use lake_auth::domain::jws::{Header, b64, signing_input};
use lake_auth::domain::platform::TokenAudience;
use lake_auth::ports::KeyFetcher;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::Clock;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Value, json};

use super::fakes::sign_in::{MemSignInIndex, RecordingIdp};
use super::fakes::{Harness, harness_with_auth};
use super::int;
use crate::application::identity::UserChange;
use crate::application::signin::AuthPorts;
use lake_kernel::domain::Tenant;

const ISSUER: &str = "https://idp.test/realms/accounts";
const STAFF_ISSUER: &str = "https://idp.test/realms/staff";

/// The fake identity provider: one ES256 key per realm.
struct Idp {
    pair: EcdsaKeyPair,
}

impl Idp {
    fn new() -> Self {
        let rng = SystemRandom::new();
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, doc.as_ref(), &rng).unwrap();
        Idp { pair }
    }

    fn jwks(&self) -> JwkSet {
        let p = self.pair.public_key().as_ref();
        JwkSet {
            keys: vec![Jwk {
                kty: "EC".into(),
                kid: Some("k0".into()),
                alg: Some("ES256".into()),
                crv: Some("P-256".into()),
                x: Some(b64(&p[1..33])),
                y: Some(b64(&p[33..65])),
                ..Jwk::default()
            }],
        }
    }

    fn sign(&self, claims: &Value) -> String {
        let header = Header {
            alg: "ES256".into(),
            kid: Some("k0".into()),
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

struct Fetcher(JwkSet);

#[async_trait]
impl KeyFetcher for Fetcher {
    async fn jwks(&self, _issuer: &str) -> AppResult<JwkSet> {
        Ok(self.0.clone())
    }
}

struct World {
    h: Harness,
    idp: Arc<Idp>,
    recorded: Arc<RecordingIdp>,
}

fn world() -> World {
    let idp = Arc::new(Idp::new());
    let recorded = Arc::new(RecordingIdp::default());
    let (keys, rec) = (idp.jwks(), recorded.clone());
    let h = harness_with_auth(move |mem, clock| {
        let clock: Arc<dyn Clock> = clock;
        let ring = |k: String| KeyRing::new(SigningKey::parse(&k).unwrap(), vec![]);
        let tokens = PlatformTokens::new(
            "http://metastore.test".into(),
            1800,
            ring(SigningKey::generate().unwrap()),
            Some(ring(SigningKey::generate().unwrap())),
            clock.clone(),
        );
        let verifier = IdTokenVerifier::new(Arc::new(Fetcher(keys)), clock);
        let staff = TrustedIssuer {
            issuer: STAFF_ISSUER.into(),
            audience: "lake-platform-console".into(),
        };
        AuthPorts {
            exchange: Some(Arc::new(TokenExchange::new(verifier, tokens, Some(staff)))),
            trusted: vec![TrustedIssuer {
                issuer: ISSUER.into(),
                audience: "lake-console".into(),
            }],
            idp: rec,
            index: Arc::new(MemSignInIndex(mem.clone(), Tenant::dev().account_id)),
        }
    });
    World { h, idp, recorded }
}

impl World {
    fn id_token(&self, iss: &str, sub: &str, email: &str, verified: bool) -> String {
        let now = self.h.clock.now().timestamp();
        let aud = if iss == STAFF_ISSUER {
            "lake-platform-console"
        } else {
            "lake-console"
        };
        self.idp.sign(&json!({
            "iss": iss, "sub": sub, "aud": aud, "iat": now, "exp": now + 300,
            "email": email, "email_verified": verified,
            "preferred_username": email.split('@').next().unwrap_or_default(),
            "groups": ["admins"],
        }))
    }

    async fn sign_in(&self, sub: &str, email: &str, workspace: Option<&str>) -> AppResult<Issued> {
        let raw = self.id_token(ISSUER, sub, email, true);
        let req = ExchangeRequest {
            subject: SubjectToken::IdToken(&raw),
            account: Some("dev"),
            workspace,
            audience: TokenAudience::Account,
        };
        self.h.services.sign_in.exchange(req).await
    }

    async fn add_user(&self, name: &str, email: Option<&str>) -> uuid::Uuid {
        let req = UserChange {
            user_name: Some(name.into()),
            email: email.map(str::to_string),
            ..Default::default()
        };
        let admin = int("admin");
        let u = self.h.services.identity.create_user(&admin, req).await;
        u.unwrap().id
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.0.lock().unwrap())
    }
}

fn denied<T: std::fmt::Debug>(r: AppResult<T>) -> bool {
    matches!(r, Err(AppError::PermissionDenied(_)))
}

// covers("AC-AUTH-01")
#[tokio::test]
async fn an_invited_user_signs_in_as_its_principal_and_the_binding_holds() {
    let w = world();
    let ana = w.add_user("ana", Some("Ana@Dev.Lake.Example")).await;
    assert_eq!(w.calls(), vec!["invite dev ana@dev.lake.example"]);
    let t = w
        .sign_in("s-ana", "ana@dev.lake.example", None)
        .await
        .unwrap();
    assert_eq!(t.claims.sub, ana.to_string());
    assert_eq!(t.claims.acct, Some(Tenant::dev().account_id));
    assert_eq!(t.claims.ws, Some(Tenant::dev().workspace_id));
    // The token is a Caller of that account, by its user name.
    let (p, account) =
        w.h.services
            .sign_in
            .authenticate(&t.access_token)
            .await
            .unwrap();
    assert_eq!((p.name.as_str(), account.name.as_str()), ("ana", "dev"));
    // The subject is bound for good: a new subject with ana's email is refused.
    assert!(denied(
        w.sign_in("s-other", "ana@dev.lake.example", None).await
    ));
    assert!(
        w.sign_in("s-ana", "ana@dev.lake.example", None)
            .await
            .is_ok()
    );
    // A user whose userName is its email needs no email column.
    w.add_user("bob@dev.lake.example", None).await;
    assert!(
        w.sign_in("s-bob", "BOB@dev.lake.example", None)
            .await
            .is_ok()
    );
    // An unknown workspace is not entered.
    assert!(denied(
        w.sign_in("s-ana", "ana@dev.lake.example", Some("nope"))
            .await
    ));
}

/// AC-AUTH-02 across the services: staff and account tokens never cross.
// covers("AC-AUTH-02")
#[tokio::test]
async fn staff_and_account_tokens_are_refused_where_the_other_belongs() {
    let w = world();
    w.add_user("ana", Some("ana@dev.lake.example")).await;
    let t = w
        .sign_in("s-ana", "ana@dev.lake.example", None)
        .await
        .unwrap();
    let staff = w.id_token(STAFF_ISSUER, "s-root", "root@staff.lake.example", true);
    let req = ExchangeRequest {
        subject: SubjectToken::IdToken(&staff),
        account: None,
        workspace: None,
        audience: TokenAudience::Staff,
    };
    let s = w.h.services.sign_in.exchange(req).await.unwrap();
    assert_eq!(
        w.h.services
            .sign_in
            .authenticate_staff(&s.access_token)
            .unwrap(),
        "root"
    );
    assert!(
        w.h.services
            .sign_in
            .authenticate(&s.access_token)
            .await
            .is_err()
    );
    assert!(
        w.h.services
            .sign_in
            .authenticate_staff(&t.access_token)
            .is_err()
    );
}

// covers("AC-AUTH-03")
#[tokio::test]
async fn deactivating_a_user_refuses_its_tokens_and_leaves_the_organization() {
    let w = world();
    let id = w.add_user("cleo", Some("cleo@dev.lake.example")).await;
    let t = w
        .sign_in("s-cleo", "cleo@dev.lake.example", None)
        .await
        .unwrap();
    w.calls();
    let off = UserChange {
        active: Some(false),
        ..Default::default()
    };
    let identity = &w.h.services.identity;
    identity
        .patch_user(&int("admin"), &id.to_string(), off)
        .await
        .unwrap();
    assert_eq!(w.calls(), vec!["remove dev cleo@dev.lake.example"]);
    assert!(denied(
        w.sign_in("s-cleo", "cleo@dev.lake.example", None).await
    ));
    assert!(matches!(
        w.h.services.sign_in.authenticate(&t.access_token).await,
        Err(AppError::Unauthenticated(_))
    ));
    // A re-scope of the old token is refused too.
    let req = ExchangeRequest {
        subject: SubjectToken::PlatformToken(&t.access_token),
        account: None,
        workspace: None,
        audience: TokenAudience::Account,
    };
    assert!(denied(w.h.services.sign_in.exchange(req).await));
    // Deleting the user removes it again and drops its binding.
    identity
        .delete_user(&int("admin"), &id.to_string())
        .await
        .unwrap();
    assert_eq!(w.calls(), vec!["remove dev cleo@dev.lake.example"]);
    assert!(w.h.mem.lock().unwrap().phase9.identity.logins.is_empty());
}

#[tokio::test]
async fn the_account_picker_lists_accounts_of_a_verified_email_only() {
    let w = world();
    w.add_user("dana", Some("dana@dev.lake.example")).await;
    let picker = |raw: String| {
        let s = w.h.services.sign_in.clone();
        async move { s.accounts(&raw).await }
    };
    let found = picker(w.id_token(ISSUER, "s-d", "dana@dev.lake.example", true))
        .await
        .unwrap();
    let names: Vec<_> = found.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, vec!["dev"]);
    let none = picker(w.id_token(ISSUER, "s-x", "x@dev.lake.example", true));
    assert!(none.await.unwrap().is_empty());
    let unverified = picker(w.id_token(ISSUER, "s-d", "dana@dev.lake.example", false));
    assert!(matches!(
        unverified.await,
        Err(AppError::Unauthenticated(_))
    ));
}

/// Without a signing key nothing signs in and no platform token verifies.
#[tokio::test]
async fn sign_in_is_refused_when_not_configured() {
    let h = super::fakes::harness();
    assert!(!h.services.sign_in.enabled());
    let r = h.services.sign_in.authenticate("a.b.c").await;
    assert!(matches!(r, Err(AppError::Unauthenticated(_))));
}
