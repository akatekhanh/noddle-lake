//! Verifying a signed storage grant (contracts/agent.proto StorageGrant):
//! base64url(grant bytes) "." base64url(Ed25519 signature over those bytes),
//! checked with the control plane's public key from this agent's own
//! configuration.

use super::super::control::proto::StorageGrant;
use crate::domain::grant::{GrantError, VerifiedGrant};
use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use prost::Message;
use ring::signature::{ED25519, UnparsedPublicKey};

/// DER prefix of an Ed25519 SubjectPublicKeyInfo; the raw key follows.
const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

pub struct GrantVerifier {
    public_key: Vec<u8>,
}

impl GrantVerifier {
    /// Reads an Ed25519 public key in SPKI PEM (`-----BEGIN PUBLIC KEY-----`).
    pub fn from_file(path: &std::path::Path) -> Result<Self> {
        let pem =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let body: String = pem
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect::<String>()
            .split_whitespace()
            .collect();
        let der = STANDARD
            .decode(body)
            .context("grant public key is not PEM")?;
        let Some(raw) = der.strip_prefix(&ED25519_SPKI_PREFIX[..]) else {
            bail!("{} is not an Ed25519 public key", path.display());
        };
        if raw.len() != 32 {
            bail!("{} is not an Ed25519 public key", path.display());
        }
        Ok(Self::from_raw(raw.to_vec()))
    }

    /// A raw 32-byte Ed25519 public key.
    pub fn from_raw(public_key: Vec<u8>) -> Self {
        Self { public_key }
    }

    /// The grant behind `token` when its signature holds and it has not expired.
    pub fn verify(&self, token: &str, now_unix_s: i64) -> Result<VerifiedGrant, GrantError> {
        let (body, signature) = token.split_once('.').ok_or(GrantError::Malformed)?;
        let bytes = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|_| GrantError::Malformed)?;
        let signature = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| GrantError::Malformed)?;
        UnparsedPublicKey::new(&ED25519, &self.public_key)
            .verify(&bytes, &signature)
            .map_err(|_| GrantError::BadSignature)?;
        let grant = StorageGrant::decode(bytes.as_slice()).map_err(|_| GrantError::Malformed)?;
        VerifiedGrant {
            principal: grant.principal,
            table_id: grant.table_id,
            location_prefix: grant.location_prefix,
            write: grant.write,
            expires_at_unix_s: grant.expires_at_unix_s,
        }
        .check(now_unix_s)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    /// A control-plane stand-in: signs grants the way the metastore does.
    pub(crate) struct Signer(Ed25519KeyPair);

    impl Signer {
        pub(crate) fn new() -> Self {
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
            Self(Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap())
        }

        pub(crate) fn verifier(&self) -> GrantVerifier {
            GrantVerifier::from_raw(self.0.public_key().as_ref().to_vec())
        }

        pub(crate) fn sign(&self, grant: &StorageGrant) -> String {
            let bytes = grant.encode_to_vec();
            let signature = self.0.sign(&bytes);
            format!(
                "{}.{}",
                URL_SAFE_NO_PAD.encode(&bytes),
                URL_SAFE_NO_PAD.encode(signature.as_ref())
            )
        }
    }

    pub(crate) fn grant(expires_at_unix_s: i64) -> StorageGrant {
        StorageGrant {
            principal: "alice".into(),
            table_id: "t1".into(),
            location_prefix: "s3://lake/metastore/a/b/t1/".into(),
            write: true,
            expires_at_unix_s,
        }
    }

    // covers("AC-HYB-01")
    #[test]
    fn verifies_signed_grants_and_rejects_tampered_foreign_and_expired_ones() {
        let signer = Signer::new();
        let token = signer.sign(&grant(2_000));
        let verified = signer.verifier().verify(&token, 1_000).unwrap();
        assert_eq!(verified.location_prefix, "s3://lake/metastore/a/b/t1/");
        assert!(verified.write);

        let (body, signature) = token.split_once('.').unwrap();
        let mut bytes = URL_SAFE_NO_PAD.decode(body).unwrap();
        bytes[1] ^= 1;
        let tampered = format!("{}.{signature}", URL_SAFE_NO_PAD.encode(&bytes));
        let check = signer.verifier().verify(&tampered, 1_000);
        assert_eq!(check, Err(GrantError::BadSignature));

        let other = Signer::new().verifier();
        assert_eq!(other.verify(&token, 1_000), Err(GrantError::BadSignature));
        assert_eq!(
            signer.verifier().verify(&token, 2_000),
            Err(GrantError::Expired)
        );
        assert_eq!(
            signer.verifier().verify("not-a-grant", 1_000),
            Err(GrantError::Malformed)
        );
    }

    #[test]
    fn reads_an_spki_pem_public_key() {
        let signer = Signer::new();
        let raw = signer.0.public_key().as_ref().to_vec();
        let mut der = ED25519_SPKI_PREFIX.to_vec();
        der.extend_from_slice(&raw);
        let pem = format!(
            "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
            STANDARD.encode(&der)
        );
        let dir = std::env::temp_dir().join(format!("lake-agent-key-{}", std::process::id()));
        std::fs::write(&dir, pem).unwrap();
        let verifier = GrantVerifier::from_file(&dir).unwrap();
        let _ = std::fs::remove_file(&dir);
        let token = signer.sign(&grant(2_000));
        assert!(verifier.verify(&token, 1_000).is_ok());
    }
}
