//! The grant signing key: an Ed25519 private key in a PKCS#8 PEM file
//! (dev/pki.sh writes one). Read once at startup.

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::signature::Ed25519KeyPair;

/// DER bytes of the single `-----BEGIN <label>-----` block in `pem`.
pub fn pem_body(pem: &str, label: &str) -> Result<Vec<u8>> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem
        .find(&begin)
        .with_context(|| format!("no {label} block"))?
        + begin.len();
    let stop = pem[start..]
        .find(&end)
        .with_context(|| format!("unterminated {label} block"))?
        + start;
    let text: String = pem[start..stop]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    Ok(STANDARD.decode(text)?)
}

pub fn load_signing_key(path: &str) -> Result<Ed25519KeyPair> {
    let pem = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    let der = pem_body(&pem, "PRIVATE KEY")?;
    match Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der) {
        Ok(key) => Ok(key),
        Err(e) => bail!("{path} is not an Ed25519 PKCS#8 key: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_pem_block() {
        let pem = "-----BEGIN PRIVATE KEY-----\nAAEC\nAw==\n-----END PRIVATE KEY-----\n";
        assert_eq!(pem_body(pem, "PRIVATE KEY").unwrap(), vec![0, 1, 2, 3]);
        assert!(pem_body(pem, "PUBLIC KEY").is_err());
    }
}
