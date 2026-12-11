use super::grant::tests::{Signer, grant};
use super::*;
use crate::domain::grant::VerifiedGrant;
use crate::ports::StorageError;
use std::sync::Mutex;

/// Records what it was asked to mint.
#[derive(Default)]
struct FakeMinter(Mutex<Vec<VerifiedGrant>>);

#[async_trait::async_trait]
impl CredentialMinter for FakeMinter {
    async fn mint(&self, grant: &VerifiedGrant) -> Result<MintedCredential, StorageError> {
        self.0.lock().unwrap().push(grant.clone());
        Ok(MintedCredential {
            access_key_id: "MINTED-AK".into(),
            secret_access_key: "MINTED-SK".into(),
            session_token: "MINTED-ST".into(),
            expires_at_unix_ms: grant.expires_at_unix_s * 1000,
            endpoint: "http://127.0.0.1:9100".into(),
            region: "us-east-1".into(),
        })
    }
}

fn proxy(signer: &Signer, minter: Arc<FakeMinter>) -> CatalogProxy {
    CatalogProxy::new("http://127.0.0.1:1", signer.verifier(), minter)
}

fn load_table(token: &str) -> Bytes {
    let body = json!({
        "metadata-location": "s3://lake/metastore/a/b/t1/metadata/00000-x.metadata.json",
        "metadata": {"format-version": 2},
        "config": {"noddle.storage-grant": token},
        "storage-credentials": [{"prefix": "s3://lake/metastore/a/b/t1/", "config": {"noddle.storage-grant": token}}],
    });
    Bytes::from(body.to_string())
}

fn later() -> i64 {
    chrono::Utc::now().timestamp() + 900
}

// covers("AC-HYB-01")
#[tokio::test]
async fn swaps_a_signed_grant_for_credentials_minted_for_exactly_its_prefix() {
    let signer = Signer::new();
    let minter = Arc::new(FakeMinter::default());
    let token = signer.sign(&grant(later()));
    let body = proxy(&signer, minter.clone())
        .swap_grants(load_table(&token))
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["config"]["s3.access-key-id"], json!("MINTED-AK"));
    assert_eq!(
        value["storage-credentials"][0]["config"]["s3.secret-access-key"],
        json!("MINTED-SK")
    );
    assert!(!String::from_utf8_lossy(&body).contains(rewrite::STORAGE_GRANT_KEY));
    let asked = minter.0.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "one grant, minted once");
    assert_eq!(asked[0].location_prefix, "s3://lake/metastore/a/b/t1/");
    assert!(asked[0].write);
}

#[tokio::test]
async fn refuses_tampered_foreign_and_expired_grants_without_minting() {
    let signer = Signer::new();
    let minter = Arc::new(FakeMinter::default());
    let mut widened = grant(later());
    let token = signer.sign(&widened);
    widened.location_prefix = "s3://lake/".into();
    let forged_body = Signer::new().sign(&widened);
    let forged = format!(
        "{}.{}",
        forged_body.split_once('.').unwrap().0,
        token.split_once('.').unwrap().1
    );
    let expired = signer.sign(&grant(chrono::Utc::now().timestamp() - 1));
    let foreign = Signer::new().sign(&grant(later()));
    for bad in [forged, expired, foreign] {
        let refused = proxy(&signer, minter.clone())
            .swap_grants(load_table(&bad))
            .await;
        let failure = refused.unwrap_err();
        assert_eq!(failure.status, StatusCode::FORBIDDEN);
        assert!(!failure.message.contains(&bad));
    }
    assert!(minter.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn responses_without_grants_pass_unchanged() {
    let signer = Signer::new();
    let body = Bytes::from_static(br#"{"namespaces":[["s1"]]}"#);
    let out = proxy(&signer, Arc::new(FakeMinter::default()))
        .swap_grants(body.clone())
        .await
        .unwrap();
    assert_eq!(out, body);
}

#[tokio::test]
async fn a_grant_planted_in_table_properties_is_never_minted() {
    let signer = Signer::new();
    let minter = Arc::new(FakeMinter::default());
    let token = signer.sign(&grant(later()));
    let body = json!({
        "metadata": {"format-version": 2, "properties": {"noddle.storage-grant": token}},
        "config": {},
    });
    let out = proxy(&signer, minter.clone())
        .swap_grants(Bytes::from(body.to_string()))
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(value, body);
    assert!(minter.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_grant_about_to_expire_is_refused_without_minting() {
    let signer = Signer::new();
    let minter = Arc::new(FakeMinter::default());
    let token = signer.sign(&grant(chrono::Utc::now().timestamp() + 30));
    let failure = proxy(&signer, minter.clone())
        .swap_grants(load_table(&token))
        .await
        .unwrap_err();
    assert_eq!(failure.status, StatusCode::FORBIDDEN);
    assert!(minter.0.lock().unwrap().is_empty());
}
