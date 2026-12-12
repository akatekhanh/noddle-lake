//! The development certificate authority for the agent stream (P-AGENT-01),
//! shared by `lake-dev-pki` (dev/pki.sh) and the e2e harness.
//!
//! The set in `dev/pki/` holds the CA, the control plane's server
//! certificate, `agent-1` .. `agent-N`, any agent named with
//! `dev/pki.sh agent <id>` (listed in `extra-agents`, re-issued with every
//! new set so they never outlive their CA), and the hybrid storage-grant key
//! pair. `issue_agent` signs one more client certificate with the current CA
//! into any directory: the e2e harness uses it for per-run agent identities
//! (business-spec tenancy.data_planes: a revoked identity is never accepted
//! again, so every run needs new ones).

use anyhow::{Context, Result, bail};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PKCS_ED25519, SanType,
};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use time::{Duration, OffsetDateTime};

/// Agent certificates are short-lived on purpose (P-AGENT-01); dev re-issues them.
const LEAF_DAYS: i64 = 30;
const CA_DAYS: i64 = 90;
const RENEW_BEFORE_DAYS: i64 = 2;
const ISSUED_FILE: &str = "issued-until";
/// Agents issued by name (`dev/pki.sh agent <id>`), one per line.
const EXTRA_AGENTS_FILE: &str = "extra-agents";
const CA_CN: &str = "noddle-lake dev CA";
/// The control plane's key for hybrid storage grants (PKCS#8).
pub const GRANT_SIGNING_KEY: &str = "grant-signing-key.pem";
/// Its public half (SPKI), which agents verify grants with.
pub const GRANT_PUBLIC_KEY: &str = "grant-public-key.pem";

/// The agent name `dev/pki.sh agent <id>` issues: `<id>` when it already
/// starts with `agent-`, else `agent-<id>`. It is the certificate's CN and
/// its file stem.
pub fn agent_name(id: &str) -> String {
    if id.starts_with("agent-") {
        id.to_string()
    } else {
        format!("agent-{id}")
    }
}

/// Valid agent names: lowercase letters, digits and hyphens.
fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        bail!("agent name {name:?} must be 1-64 of [a-z0-9-]");
    }
    Ok(())
}

/// Names of the agents listed in `extra-agents`.
pub fn extra_agents(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join(EXTRA_AGENTS_FILE)).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// Every agent of the set: `agent-1` .. `agent-<agents>` plus the extra ones.
pub fn agent_names(dir: &Path, agents: u32) -> Vec<String> {
    let mut names: Vec<String> = (1..=agents).map(|n| format!("agent-{n}")).collect();
    for extra in extra_agents(dir) {
        if !names.contains(&extra) {
            names.push(extra);
        }
    }
    names
}

fn file_names(dir: &Path, agents: u32) -> Vec<String> {
    let mut names: Vec<String> = [
        "ca.pem",
        "ca-key.pem",
        "server.pem",
        "server-key.pem",
        GRANT_SIGNING_KEY,
        GRANT_PUBLIC_KEY,
    ]
    .map(String::from)
    .to_vec();
    for agent in agent_names(dir, agents) {
        names.push(format!("{agent}.pem"));
        names.push(format!("{agent}-key.pem"));
    }
    names
}

/// When the current set expires (epoch seconds), if recorded.
fn issued_until(dir: &Path) -> Option<i64> {
    let text = std::fs::read_to_string(dir.join(ISSUED_FILE)).ok()?;
    text.trim().parse().ok()
}

/// True when every file exists and the set stays valid long enough.
pub fn is_current(dir: &Path, agents: u32) -> bool {
    if !file_names(dir, agents)
        .iter()
        .all(|name| dir.join(name).exists())
    {
        return false;
    }
    let Some(until) = issued_until(dir) else {
        return false;
    };
    let renew_at = OffsetDateTime::now_utc() + Duration::days(RENEW_BEFORE_DAYS);
    until > renew_at.unix_timestamp()
}

/// Makes the set current; returns true when it issued a new one.
pub fn ensure(dir: &Path, agents: u32, force: bool) -> Result<bool> {
    std::fs::create_dir_all(dir)?;
    if !force && is_current(dir, agents) {
        return Ok(false);
    }
    issue_all(dir, agents)?;
    Ok(true)
}

/// A new CA, server, agents and grant keys (the CA key is never reused).
pub fn issue_all(dir: &Path, agents: u32) -> Result<()> {
    let now = OffsetDateTime::now_utc();
    let ca_key = KeyPair::generate()?;
    let params = ca_params(now)?;
    let ca_cert = params.self_signed(&ca_key)?;
    write(dir, "ca.pem", &ca_cert.pem(), &ca_key, "ca-key.pem")?;
    let issuer = Issuer::new(params, ca_key);
    let until = now + Duration::days(LEAF_DAYS);

    let server = leaf_params("localhost", now, until, ExtendedKeyUsagePurpose::ServerAuth)?;
    issue_leaf(dir, "server", server, &issuer)?;
    for agent in agent_names(dir, agents) {
        let params = leaf_params(&agent, now, until, ExtendedKeyUsagePurpose::ClientAuth)?;
        issue_leaf(dir, &agent, params, &issuer)?;
    }
    issue_grant_keys(dir)?;
    std::fs::write(dir.join(ISSUED_FILE), until.unix_timestamp().to_string())?;
    Ok(())
}

/// `dev/pki.sh agent <id>`: adds `agent_name(id)` to the set in `dir`
/// (making the set current first) and returns the name. Idempotent.
pub fn add_named_agent(dir: &Path, agents: u32, id: &str) -> Result<String> {
    let name = agent_name(id);
    check_name(&name)?;
    let mut extra = extra_agents(dir);
    if !extra.contains(&name) {
        extra.push(name.clone());
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(EXTRA_AGENTS_FILE), extra.join("\n") + "\n")?;
    }
    if !ensure(dir, agents, false)? && !dir.join(format!("{name}.pem")).exists() {
        issue_agent(dir, dir, &name)?;
    }
    Ok(name)
}

/// Signs a client certificate with CN `name` under the CA in `ca_dir` and
/// writes `<name>.pem` / `<name>-key.pem` into `out_dir`. It expires with
/// the current set, so it never outlives its CA.
pub fn issue_agent(ca_dir: &Path, out_dir: &Path, name: &str) -> Result<()> {
    check_name(name)?;
    let pem = std::fs::read_to_string(ca_dir.join("ca-key.pem"))
        .with_context(|| format!("read the dev CA key in {}", ca_dir.display()))?;
    let ca_key = KeyPair::from_pem(&pem).context("parse the dev CA key")?;
    let now = OffsetDateTime::now_utc();
    // Same subject and key as the CA certificate: the issuer name and key
    // identifier of the leaf match it.
    let issuer = Issuer::new(ca_params(now)?, ca_key);
    let until = issued_until(ca_dir)
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok())
        .unwrap_or(now + Duration::days(LEAF_DAYS));
    std::fs::create_dir_all(out_dir)?;
    let params = leaf_params(name, now, until, ExtendedKeyUsagePurpose::ClientAuth)?;
    issue_leaf(out_dir, name, params, &issuer)
}

/// Hybrid (R-07): the control plane signs storage grants with the private
/// key; agents verify them with the public key from their own configuration.
fn issue_grant_keys(dir: &Path) -> Result<()> {
    let key = KeyPair::generate_for(&PKCS_ED25519)?;
    write_private(&dir.join(GRANT_SIGNING_KEY), &key.serialize_pem())?;
    std::fs::write(dir.join(GRANT_PUBLIC_KEY), key.public_key_pem())?;
    Ok(())
}

fn ca_params(now: OffsetDateTime) -> Result<CertificateParams> {
    let mut params = CertificateParams::new(Vec::<String>::new())?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.distinguished_name.push(DnType::CommonName, CA_CN);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params.not_before = now - Duration::hours(1);
    params.not_after = now + Duration::days(CA_DAYS);
    Ok(params)
}

/// The server gets SANs localhost and 127.0.0.1; an agent's CN is its id.
fn leaf_params(
    common_name: &str,
    now: OffsetDateTime,
    until: OffsetDateTime,
    usage: ExtendedKeyUsagePurpose,
) -> Result<CertificateParams> {
    let is_server = usage == ExtendedKeyUsagePurpose::ServerAuth;
    let names = if is_server {
        vec!["localhost".to_string()]
    } else {
        vec![]
    };
    let mut params = CertificateParams::new(names)?;
    if is_server {
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        params.subject_alt_names.push(SanType::IpAddress(loopback));
    }
    params
        .distinguished_name
        .push(DnType::CommonName, common_name);
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![usage];
    params.not_before = now - Duration::hours(1);
    params.not_after = until;
    Ok(params)
}

fn issue_leaf(
    dir: &Path,
    name: &str,
    params: CertificateParams,
    issuer: &Issuer<'_, KeyPair>,
) -> Result<()> {
    let key = KeyPair::generate()?;
    let cert = params.signed_by(&key, issuer)?;
    write(
        dir,
        &format!("{name}.pem"),
        &cert.pem(),
        &key,
        &format!("{name}-key.pem"),
    )
}

fn write(dir: &Path, cert_name: &str, cert_pem: &str, key: &KeyPair, key_name: &str) -> Result<()> {
    std::fs::write(dir.join(cert_name), cert_pem)?;
    write_private(&dir.join(key_name), &key.serialize_pem())
}

/// Writes `text` readable by the owner only (keys, tokens).
pub fn write_private(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("write {}", path.display()))?;
    // `mode` applies only when the file is created.
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lake-pki-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn names_get_the_agent_prefix_once() {
        assert_eq!(agent_name("byoc"), "agent-byoc");
        assert_eq!(agent_name("agent-byoc"), "agent-byoc");
        assert!(check_name("agent-Bad").is_err());
        assert!(check_name("agent-e2e-1a2b-x").is_ok());
    }

    #[test]
    fn named_agents_join_the_set_and_survive_a_new_one() {
        let dir = scratch();
        assert!(ensure(&dir, 1, false).unwrap());
        assert!(!ensure(&dir, 1, false).unwrap(), "a current set is kept");
        assert_eq!(add_named_agent(&dir, 1, "byoc").unwrap(), "agent-byoc");
        assert!(dir.join("agent-byoc-key.pem").exists());
        assert!(is_current(&dir, 1));
        std::fs::remove_file(dir.join("agent-byoc.pem")).unwrap();
        assert!(!is_current(&dir, 1), "a missing named agent renews the set");
        assert!(ensure(&dir, 1, false).unwrap());
        assert!(dir.join("agent-byoc.pem").exists());
        let out = dir.join("run");
        issue_agent(&dir, &out, "agent-e2e-1234-x").unwrap();
        let pem = std::fs::read_to_string(out.join("agent-e2e-1234-x.pem")).unwrap();
        assert!(pem.starts_with("-----BEGIN CERTIFICATE-----"));
        let mode = std::fs::metadata(out.join("agent-e2e-1234-x-key.pem"))
            .unwrap()
            .permissions();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(mode.mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
