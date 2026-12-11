//! lake-dev-pki: a development certificate authority for the agent stream
//! (P-AGENT-01). Writes into the gitignored `dev/pki/`:
//!
//!   ca.pem / ca-key.pem          the dev CA
//!   server.pem / server-key.pem  the control plane's AgentControl server
//!                                (SAN localhost, 127.0.0.1)
//!   agent-N.pem / agent-N-key.pem  one client certificate per agent;
//!                                the CN is the agent id
//!   grant-signing-key.pem        hybrid: the control plane's Ed25519 key
//!                                for storage grants (PKCS#8)
//!   grant-public-key.pem         hybrid: its public half (SPKI), which the
//!                                agents verify grants with
//!
//! Idempotent: a complete set that is valid for more than two more days is
//! kept as is; anything else regenerates the whole set (the CA key is never
//! reused across sets). Prints the LAKE_AGENT_TLS_* lines per process and the
//! LAKE_GRANT_SIGNING_KEY (metastore) / LAKE_GRANT_PUBLIC_KEY (agent) lines.
//!
//!   dev/pki.sh                 # agents agent-1, agent-2
//!   dev/pki.sh --agents 3      # agent-1 .. agent-3
//!   dev/pki.sh --force         # always regenerate

use anyhow::{Context, Result, bail};
use lake_e2e::harness::env::repo_root;
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PKCS_ED25519, SanType,
};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use time::{Duration, OffsetDateTime};

/// Agent certificates are short-lived on purpose (P-AGENT-01); dev re-issues them.
const LEAF_DAYS: i64 = 30;
const CA_DAYS: i64 = 90;
const RENEW_BEFORE_DAYS: i64 = 2;
const ISSUED_FILE: &str = "issued-until";
const GRANT_SIGNING_KEY: &str = "grant-signing-key.pem";
const GRANT_PUBLIC_KEY: &str = "grant-public-key.pem";

struct Options {
    agents: u32,
    force: bool,
}

fn main() -> Result<()> {
    let options = parse_options()?;
    let dir = repo_root().join("dev/pki");
    std::fs::create_dir_all(&dir)?;
    if options.force || !is_current(&dir, options.agents) {
        issue_all(&dir, options.agents)?;
        eprintln!(
            "dev/pki: issued a new CA, server and {} agent certificates",
            options.agents
        );
    } else {
        eprintln!("dev/pki: certificates are current; nothing to do");
    }
    print_env(&dir, options.agents);
    Ok(())
}

fn parse_options() -> Result<Options> {
    let mut options = Options {
        agents: 2,
        force: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--force" => options.force = true,
            "--agents" => {
                let value = args.next().context("--agents needs a number")?;
                options.agents = value.parse().context("--agents needs a number")?;
            }
            other => bail!("unknown argument {other}; usage: lake-dev-pki [--agents N] [--force]"),
        }
    }
    Ok(options)
}

fn file_names(agents: u32) -> Vec<String> {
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
    for n in 1..=agents {
        names.push(format!("agent-{n}.pem"));
        names.push(format!("agent-{n}-key.pem"));
    }
    names
}

/// True when every file exists and the set stays valid long enough.
fn is_current(dir: &Path, agents: u32) -> bool {
    if !file_names(agents)
        .iter()
        .all(|name| dir.join(name).exists())
    {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(dir.join(ISSUED_FILE)) else {
        return false;
    };
    let Ok(until) = text.trim().parse::<i64>() else {
        return false;
    };
    let renew_at = OffsetDateTime::now_utc() + Duration::days(RENEW_BEFORE_DAYS);
    until > renew_at.unix_timestamp()
}

fn issue_all(dir: &Path, agents: u32) -> Result<()> {
    let now = OffsetDateTime::now_utc();
    let ca_key = KeyPair::generate()?;
    let ca_params = ca_params(now)?;
    let ca_cert = ca_params.self_signed(&ca_key)?;
    write(dir, "ca.pem", &ca_cert.pem(), &ca_key, "ca-key.pem")?;
    let issuer = Issuer::new(ca_params, ca_key);

    let server = leaf_params("localhost", now, ExtendedKeyUsagePurpose::ServerAuth)?;
    issue_leaf(dir, "server", server, &issuer)?;
    for n in 1..=agents {
        let id = format!("agent-{n}");
        let params = leaf_params(&id, now, ExtendedKeyUsagePurpose::ClientAuth)?;
        issue_leaf(dir, &id, params, &issuer)?;
    }
    issue_grant_keys(dir)?;
    let until = now + Duration::days(LEAF_DAYS);
    std::fs::write(dir.join(ISSUED_FILE), until.unix_timestamp().to_string())?;
    Ok(())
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
    params
        .distinguished_name
        .push(DnType::CommonName, "noddle-lake dev CA");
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
    params.not_after = now + Duration::days(LEAF_DAYS);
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

/// Keys are readable by the owner only.
fn write_private(path: &PathBuf, pem: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("write {}", path.display()))?;
    file.write_all(pem.as_bytes())?;
    Ok(())
}

/// The metastore reads LAKE_AGENT_SERVER_TLS_*; each agent reads LAKE_AGENT_TLS_*
/// with its own files, so agent lines go in that agent's environment.
fn print_env(dir: &Path, agents: u32) {
    let path = |name: &str| dir.join(name).display().to_string();
    println!("# lake-metastore (AgentControl server; requires client certificates from this CA)");
    println!("LAKE_AGENT_SERVER_TLS_CA={}", path("ca.pem"));
    println!("LAKE_AGENT_SERVER_TLS_CERT={}", path("server.pem"));
    println!("LAKE_AGENT_SERVER_TLS_KEY={}", path("server-key.pem"));
    println!("# lake-metastore, LAKE_DEPLOYMENT_MODE=hybrid only (signs storage grants)");
    println!("LAKE_GRANT_SIGNING_KEY={}", path(GRANT_SIGNING_KEY));
    println!("# lake-agent, LAKE_DEPLOYMENT_MODE=hybrid only (verifies storage grants)");
    println!("LAKE_GRANT_PUBLIC_KEY={}", path(GRANT_PUBLIC_KEY));
    for n in 1..=agents {
        println!("# lake-agent agent-{n} (client certificate; CN = agent id)");
        println!("LAKE_AGENT_TLS_CA={}", path("ca.pem"));
        println!("LAKE_AGENT_TLS_CERT={}", path(&format!("agent-{n}.pem")));
        println!("LAKE_AGENT_TLS_KEY={}", path(&format!("agent-{n}-key.pem")));
    }
}
