//! Hybrid CredentialVendor (R-07, AC-HYB-01): the metastore holds no storage
//! credential and no key that can mint one. After the usual checks it signs a
//! StorageGrant (contracts/agent.proto) with its Ed25519 key; the data-plane
//! agent's catalog proxy verifies it and mints credentials for exactly that
//! prefix, access and expiry.

mod key;

use anyhow::Result;
use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration, Utc};
use prost::Message;
use ring::signature::Ed25519KeyPair;

use super::grpc::proto::StorageGrant;
use lake_catalog::domain::securable::split_s3_url;
use lake_catalog::ports::{
    Access, CredentialRequest, CredentialVendor, SignedGrant, VendedCredential,
};
use lake_kernel::application::{AppError, AppResult};

/// Scope cut (architecture.yaml rollout.phase_3): only the data plane mints
/// storage credentials in hybrid, and it does so for platform jobs only.
pub const HYBRID_EXTERNAL_DENIED: &str = "PERMISSION_DENIED: in hybrid deployments storage \
credentials are minted only inside the customer's data plane; external engines get none.";

pub struct SignedGrantVendor {
    key: Ed25519KeyPair,
    /// Lifetime of a grant; the credentials minted from it end with it.
    ttl_secs: u32,
}

impl SignedGrantVendor {
    /// Reads the PKCS#8 PEM signing key (LAKE_GRANT_SIGNING_KEY) at startup.
    pub fn from_file(path: &str, ttl_secs: u32) -> Result<Self> {
        Ok(SignedGrantVendor {
            key: key::load_signing_key(path)?,
            ttl_secs,
        })
    }

    pub fn new(key: Ed25519KeyPair, ttl_secs: u32) -> Self {
        SignedGrantVendor { key, ttl_secs }
    }

    /// base64url(grant bytes) "." base64url(signature over those bytes).
    fn sign(&self, grant: &StorageGrant) -> String {
        let bytes = grant.encode_to_vec();
        let signature = self.key.sign(&bytes);
        format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(&bytes),
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        )
    }
}

/// `s3://bucket/prefix/` of a table location; never a whole bucket.
fn location_prefix(location: &str) -> AppResult<String> {
    let (_, prefix) = split_s3_url(location)?;
    if prefix.trim_matches('/').is_empty() {
        return Err(AppError::invalid(
            "refusing to grant access to a whole bucket",
        ));
    }
    Ok(format!("{}/", location.trim_end_matches('/')))
}

#[async_trait]
impl CredentialVendor for SignedGrantVendor {
    async fn vend(&self, request: &CredentialRequest) -> AppResult<VendedCredential> {
        if request.external {
            return Err(AppError::PermissionDenied(HYBRID_EXTERNAL_DENIED.into()));
        }
        let expires_at = Utc::now() + Duration::seconds(i64::from(self.ttl_secs));
        let grant = StorageGrant {
            principal: request.principal.clone(),
            table_id: request.table_id.to_string(),
            location_prefix: location_prefix(&request.location)?,
            write: request.access == Access::ReadWrite,
            expires_at_unix_s: expires_at.timestamp(),
        };
        Ok(VendedCredential::Grant(SignedGrant {
            token: self.sign(&grant),
            expires_at,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{ED25519, KeyPair, UnparsedPublicKey};

    fn vendor() -> (SignedGrantVendor, Vec<u8>) {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let public = key.public_key().as_ref().to_vec();
        (SignedGrantVendor::new(key, 900), public)
    }

    fn request(external: bool, access: Access) -> CredentialRequest {
        CredentialRequest {
            location: "s3://lake/metastore/a/b/t1".into(),
            access,
            principal: "alice".into(),
            table_id: uuid::Uuid::nil(),
            external,
            tenant: lake_kernel::domain::Tenant::dev(),
        }
    }

    fn token(v: VendedCredential) -> String {
        match v {
            VendedCredential::Grant(g) => g.token,
            VendedCredential::Keys(_) => panic!("hybrid vends no keys"),
        }
    }

    // covers("AC-HYB-01")
    #[tokio::test]
    async fn signs_a_verifiable_grant_and_carries_no_key() {
        let (vendor, public) = vendor();
        let t = token(
            vendor
                .vend(&request(false, Access::ReadWrite))
                .await
                .unwrap(),
        );
        let (body, signature) = t.split_once('.').unwrap();
        let bytes = URL_SAFE_NO_PAD.decode(body).unwrap();
        let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
        UnparsedPublicKey::new(&ED25519, &public)
            .verify(&bytes, &signature)
            .unwrap();
        let grant = StorageGrant::decode(bytes.as_slice()).unwrap();
        assert_eq!(grant.location_prefix, "s3://lake/metastore/a/b/t1/");
        assert!(grant.write);
        assert_eq!(grant.principal, "alice");
        let ttl = grant.expires_at_unix_s - Utc::now().timestamp();
        assert!((890..=900).contains(&ttl), "{ttl}");

        let mut tampered = bytes.clone();
        tampered[0] ^= 1;
        let check = UnparsedPublicKey::new(&ED25519, &public).verify(&tampered, &signature);
        assert!(check.is_err());
    }

    #[tokio::test]
    async fn read_grants_do_not_write_and_external_callers_get_nothing() {
        let (vendor, _) = vendor();
        let t = token(vendor.vend(&request(false, Access::Read)).await.unwrap());
        let bytes = URL_SAFE_NO_PAD
            .decode(t.split_once('.').unwrap().0)
            .unwrap();
        assert!(!StorageGrant::decode(bytes.as_slice()).unwrap().write);
        let denied = vendor.vend(&request(true, Access::Read)).await;
        assert!(
            matches!(denied, Err(AppError::PermissionDenied(m)) if m == HYBRID_EXTERNAL_DENIED)
        );
        let mut whole = request(false, Access::Read);
        whole.location = "s3://lake".into();
        assert!(vendor.vend(&whole).await.is_err());
    }
}
