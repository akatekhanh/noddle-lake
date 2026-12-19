//! The exchange with in-memory fakes (business-spec AC-AUTH-01..03).

mod fakes;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use lake_kernel::application::AppError;
use uuid::Uuid;

use super::*;
use crate::domain::claims::TrustedIssuer;
use crate::domain::exchange::DirectoryUser;
use crate::domain::platform::TokenAudience;
use fakes::*;

const NOW: i64 = 1_800_000_000;
const ACME: Uuid = Uuid::from_u128(0xA);
const W0: Uuid = Uuid::from_u128(0xA0);
const W1: Uuid = Uuid::from_u128(0xA1);
const ANA: Uuid = Uuid::from_u128(1);
const OFF: Uuid = Uuid::from_u128(2);
const BOB: Uuid = Uuid::from_u128(3);

struct World {
    clock: Arc<TestClock>,
    idp: IdpKey,
    staff_idp: IdpKey,
    fetcher: Arc<FakeFetcher>,
    dir: FakeDirectory,
    ex: TokenExchange,
}

fn user(id: Uuid, name: &str, active: bool) -> (DirectoryUser, String) {
    let u = DirectoryUser {
        id,
        name: name.into(),
        active,
    };
    (u, format!("{name}@acme.example"))
}

fn ring() -> KeyRing {
    KeyRing::new(
        SigningKey::parse(&SigningKey::generate().unwrap()).unwrap(),
        vec![],
    )
}

fn world() -> World {
    let clock = Arc::new(TestClock::at(NOW));
    let (idp, staff_idp) = (IdpKey::new("k1"), IdpKey::new("s1"));
    let fetcher = Arc::new(FakeFetcher::default());
    fetcher.publish(ISSUER, &[&idp]);
    fetcher.publish(STAFF_ISSUER, &[&staff_idp]);
    let mut acme = fakes::FakeAccount {
        users: vec![
            user(ANA, "ana", true),
            user(OFF, "off", false),
            user(BOB, "bob", true),
        ],
        default_ws: W0,
        ..Default::default()
    };
    acme.workspaces.insert("analytics".into(), W1);
    acme.members.insert((ANA, W1));
    let dir = FakeDirectory {
        staff: vec!["root".into()],
        ..Default::default()
    };
    dir.accounts
        .lock()
        .unwrap()
        .insert("acme".into(), (ACME, acme));
    let tokens = PlatformTokens::new(
        "https://lake.test".into(),
        1800,
        ring(),
        Some(ring()),
        clock.clone(),
    );
    let staff = TrustedIssuer {
        issuer: STAFF_ISSUER.into(),
        audience: STAFF_CLIENT.into(),
    };
    let ex = TokenExchange::new(
        IdTokenVerifier::new(fetcher.clone(), clock.clone()),
        tokens,
        Some(staff),
    );
    World {
        clock,
        idp,
        staff_idp,
        fetcher,
        dir,
        ex,
    }
}

impl World {
    fn id_token(&self, sub: &str, email: &str, verified: bool) -> String {
        self.idp.sign(&id_claims(ISSUER, sub, email, verified, NOW))
    }

    async fn sign_in(&self, token: &str, workspace: Option<&str>) -> Result<Issued, AppError> {
        let req = ExchangeRequest {
            subject: SubjectToken::IdToken(token),
            account: Some("acme"),
            workspace,
            audience: TokenAudience::Account,
        };
        self.ex.exchange(&self.dir, req).await
    }
}

fn denied(r: Result<Issued, AppError>) -> bool {
    matches!(r, Err(AppError::PermissionDenied(_)))
}

fn unauthenticated(r: Result<Issued, AppError>) -> bool {
    matches!(r, Err(AppError::Unauthenticated(_)))
}

// covers("AC-AUTH-01")
#[tokio::test]
async fn a_verified_user_gets_a_token_of_that_account_only() {
    let w = world();
    let t = w
        .sign_in(&w.id_token("s-ana", "Ana@Acme.Example", true), None)
        .await
        .unwrap();
    assert!(t.expires_in <= 1800);
    assert_eq!(t.claims.sub, ANA.to_string());
    assert_eq!((t.claims.acct, t.claims.ws), (Some(ACME), Some(W0)));
    assert_eq!(t.claims.aud, "noddle-lake");
    let verified =
        w.ex.tokens()
            .verify(TokenAudience::Account, &t.access_token)
            .unwrap();
    assert_eq!(verified, t.claims);
    let body = serde_json::to_string(&verified).unwrap();
    assert!(
        !body.contains("groups") && !body.contains("roles"),
        "no group or role claims"
    );
    // A named workspace the user is a member of.
    let t = w
        .sign_in(
            &w.id_token("s-ana", "ana@acme.example", true),
            Some("analytics"),
        )
        .await
        .unwrap();
    assert_eq!(t.claims.ws, Some(W1));
}

// covers("AC-AUTH-02")
#[tokio::test]
async fn untrusted_unverified_inactive_unknown_and_rebound_sign_ins_are_refused() {
    let w = world();
    let rogue = IdpKey::new("k1");
    let forged = rogue.sign(&id_claims(ISSUER, "s-ana", "ana@acme.example", true, NOW));
    assert!(unauthenticated(w.sign_in(&forged, None).await), "wrong key");
    let other = w.idp.sign(&id_claims(
        "https://evil.test",
        "s-ana",
        "ana@acme.example",
        true,
        NOW,
    ));
    assert!(
        unauthenticated(w.sign_in(&other, None).await),
        "untrusted issuer"
    );
    assert!(unauthenticated(
        w.sign_in(&w.id_token("s-ana", "ana@acme.example", false), None)
            .await
    ));
    assert!(denied(
        w.sign_in(&w.id_token("s-off", "off@acme.example", true), None)
            .await
    ));
    assert!(denied(
        w.sign_in(&w.id_token("s-x", "nobody@acme.example", true), None)
            .await
    ));
    assert!(denied(
        w.sign_in(
            &w.id_token("s-bob", "bob@acme.example", true),
            Some("analytics")
        )
        .await
    ));
    // Bind ana's subject, then a renamed email naming bob is refused, and a
    // new subject with ana's email cannot take her over.
    w.sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
        .await
        .unwrap();
    assert!(denied(
        w.sign_in(&w.id_token("s-ana", "bob@acme.example", true), None)
            .await
    ));
    assert!(denied(
        w.sign_in(&w.id_token("s-new", "ana@acme.example", true), None)
            .await
    ));
    // The bound subject signs in with an unverified email.
    assert!(
        w.sign_in(&w.id_token("s-ana", "ana@acme.example", false), None)
            .await
            .is_ok()
    );
    let req = ExchangeRequest {
        subject: SubjectToken::IdToken(&w.id_token("s-ana", "ana@acme.example", true)),
        account: Some("other"),
        workspace: None,
        audience: TokenAudience::Account,
    };
    assert!(denied(w.ex.exchange(&w.dir, req).await), "unknown account");
}

// covers("AC-AUTH-02")
#[tokio::test]
async fn account_and_staff_tokens_never_cross() {
    let w = world();
    let account = w
        .sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
        .await
        .unwrap();
    assert!(
        w.ex.tokens()
            .verify(TokenAudience::Staff, &account.access_token)
            .is_err()
    );
    let staff_id = w.staff_idp.sign(&id_claims(
        STAFF_ISSUER,
        "s-root",
        "root@staff.example",
        true,
        NOW,
    ));
    let req = ExchangeRequest {
        subject: SubjectToken::IdToken(&staff_id),
        account: None,
        workspace: None,
        audience: TokenAudience::Staff,
    };
    let staff = w.ex.exchange(&w.dir, req).await.unwrap();
    assert_eq!(
        (staff.claims.sub.as_str(), staff.claims.acct),
        ("root", None)
    );
    assert!(
        w.ex.tokens()
            .verify(TokenAudience::Account, &staff.access_token)
            .is_err()
    );
    assert!(
        w.ex.tokens()
            .verify(TokenAudience::Staff, &staff.access_token)
            .is_ok()
    );
    // An account-realm token is not a staff sign-in.
    let req = ExchangeRequest {
        subject: SubjectToken::IdToken(&w.id_token("s-ana", "ana@acme.example", true)),
        ..req
    };
    assert!(unauthenticated(w.ex.exchange(&w.dir, req).await));
    // A staff-realm person without a staff role.
    let nobody = w.staff_idp.sign(&id_claims(
        STAFF_ISSUER,
        "s-x",
        "x@staff.example",
        true,
        NOW,
    ));
    let req = ExchangeRequest {
        subject: SubjectToken::IdToken(&nobody),
        ..req
    };
    assert!(denied(w.ex.exchange(&w.dir, req).await));
}

// covers("AC-AUTH-03")
#[tokio::test]
async fn rescoping_keeps_the_principal_and_refuses_a_deactivated_user() {
    let w = world();
    let t = w
        .sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
        .await
        .unwrap();
    let req = ExchangeRequest {
        subject: SubjectToken::PlatformToken(&t.access_token),
        account: Some("ignored"),
        workspace: Some("analytics"),
        audience: TokenAudience::Account,
    };
    let moved = w.ex.exchange(&w.dir, req).await.unwrap();
    assert_eq!(
        (
            moved.claims.sub.as_str(),
            moved.claims.acct,
            moved.claims.ws
        ),
        (t.claims.sub.as_str(), Some(ACME), Some(W1))
    );
    w.dir
        .accounts
        .lock()
        .unwrap()
        .get_mut("acme")
        .unwrap()
        .1
        .users[0]
        .0
        .active = false;
    assert!(denied(w.ex.exchange(&w.dir, req).await));
    assert!(denied(
        w.sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
            .await
    ));
}

#[tokio::test]
async fn a_suspended_account_admits_only_its_while_suspended_users() {
    let w = world();
    w.dir
        .accounts
        .lock()
        .unwrap()
        .get_mut("acme")
        .unwrap()
        .1
        .suspended = true;
    assert!(denied(
        w.sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
            .await
    ));
    w.dir
        .accounts
        .lock()
        .unwrap()
        .get_mut("acme")
        .unwrap()
        .1
        .while_suspended
        .insert(ANA);
    assert!(
        w.sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn platform_tokens_expire_and_refuse_tampering() {
    let w = world();
    let t = w
        .sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
        .await
        .unwrap();
    let mut forged = t.access_token.clone();
    forged.pop();
    forged.push(if t.access_token.ends_with('A') {
        'B'
    } else {
        'A'
    });
    assert!(
        w.ex.tokens()
            .verify(TokenAudience::Account, &forged)
            .is_err()
    );
    w.clock.advance(1801);
    assert!(
        w.ex.tokens()
            .verify(TokenAudience::Account, &t.access_token)
            .is_err()
    );
}

#[tokio::test]
async fn a_rotated_previous_key_still_verifies() {
    let clock = Arc::new(TestClock::at(NOW));
    let old = SigningKey::generate().unwrap();
    let before = PlatformTokens::new(
        "i".into(),
        600,
        KeyRing::new(SigningKey::parse(&old).unwrap(), vec![]),
        None,
        clock.clone(),
    );
    let subject = Subject {
        audience: TokenAudience::Account,
        sub: ANA.to_string(),
        acct: Some(ACME),
        ws: Some(W0),
        amr: vec![],
    };
    let (token, _) = before.sign(subject).unwrap();
    let after = PlatformTokens::new(
        "i".into(),
        600,
        KeyRing::new(
            SigningKey::parse(&SigningKey::generate().unwrap()).unwrap(),
            vec![SigningKey::parse(&old).unwrap()],
        ),
        None,
        clock,
    );
    assert!(after.verify(TokenAudience::Account, &token).is_ok());
}

#[tokio::test]
async fn unknown_key_ids_refetch_the_keys_at_most_every_30_seconds() {
    let w = world();
    w.sign_in(&w.id_token("s-ana", "ana@acme.example", true), None)
        .await
        .unwrap();
    assert_eq!(w.fetcher.fetches.load(Ordering::SeqCst), 1);
    let rotated = IdpKey::new("k2");
    w.fetcher.publish(ISSUER, &[&w.idp, &rotated]);
    let token = rotated.sign(&id_claims(ISSUER, "s-ana", "ana@acme.example", true, NOW));
    assert!(
        unauthenticated(w.sign_in(&token, None).await),
        "within 30 s of the last fetch"
    );
    assert_eq!(w.fetcher.fetches.load(Ordering::SeqCst), 1);
    w.clock.advance(31);
    let token = rotated.sign(&id_claims(
        ISSUER,
        "s-ana",
        "ana@acme.example",
        true,
        NOW + 31,
    ));
    assert!(w.sign_in(&token, None).await.is_ok());
    assert_eq!(w.fetcher.fetches.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_account_picker_needs_a_verified_email() {
    let w = world();
    let found =
        w.ex.accounts(&w.dir, &w.id_token("s-ana", "ana@acme.example", true))
            .await
            .unwrap();
    assert_eq!(
        found.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["acme"]
    );
    let none =
        w.ex.accounts(&w.dir, &w.id_token("s-off", "off@acme.example", true))
            .await
            .unwrap();
    assert!(none.is_empty(), "inactive users list nothing");
    let r =
        w.ex.accounts(&w.dir, &w.id_token("s-ana", "ana@acme.example", false))
            .await;
    assert!(matches!(r, Err(AppError::Unauthenticated(_))));
}
