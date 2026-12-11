//! The mTLS channel to AgentControl. The agent's identity is its client
//! certificate (CN = agent id), never a shared secret (P-AGENT-01).

use crate::config::TlsFiles;
use anyhow::{Context, Result};
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Identity};

/// Reads the PEM files once at startup.
#[derive(Clone)]
pub struct TlsMaterial {
    ca: Vec<u8>,
    cert: Vec<u8>,
    key: Vec<u8>,
}

impl TlsMaterial {
    pub fn load(files: &TlsFiles) -> Result<Self> {
        let read = |path: &std::path::Path| {
            std::fs::read(path).with_context(|| format!("read {}", path.display()))
        };
        Ok(Self {
            ca: read(&files.ca)?,
            cert: read(&files.cert)?,
            key: read(&files.key)?,
        })
    }
}

/// Dials `url` (https://host:port) and completes the mutual TLS handshake.
pub async fn connect(url: &str, tls: &TlsMaterial) -> Result<Channel> {
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split([':', '/']).next())
        .context("control URL has no host")?;
    let config = ClientTlsConfig::new()
        .ca_certificate(Certificate::from_pem(&tls.ca))
        .identity(Identity::from_pem(&tls.cert, &tls.key))
        .domain_name(host);
    let channel = Channel::from_shared(url.to_string())
        .context("control URL")?
        .tls_config(config)?
        .connect_timeout(std::time::Duration::from_secs(5))
        .connect()
        .await
        .with_context(|| format!("connect {url}"))?;
    Ok(channel)
}
