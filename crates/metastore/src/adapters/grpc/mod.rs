//! Agent stream server (contracts/agent.proto) - the scheduler's adapter.
//!
//! The data-plane agent dials OUT to this server over mutual TLS; a client
//! certificate signed by the configured CA is required and its CN is the
//! agent's identity (P-AGENT-01). This module builds only the server half of
//! the protocol: the control plane has no code path that dials an agent
//! (tests/contract_guards.rs guards it).

pub mod agent_relay;
mod registry;
mod session;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use tokio::sync::mpsc;
use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};
use tonic::transport::{Certificate, Identity, Server, ServerTlsConfig};
use tonic::{Request, Response, Status, Streaming};

use crate::application::scheduler::SchedulerService;
use crate::application::tenancy::data_planes::DataPlaneService;
use crate::domain::Refusal;
pub use agent_relay::AgentRelay;
pub use registry::AgentRegistry;

/// Generated server half of agent.proto.
#[allow(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::unwrap_used,
    clippy::expect_used
)]
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/server/noddle.lake.agent.v1.rs"));
}

use proto::agent_control_server::{AgentControl, AgentControlServer};
use proto::{AgentMessage, ControlMessage};

/// PEM material for mutual TLS.
#[derive(Clone)]
pub struct AgentTls {
    pub cert_pem: Vec<u8>,
    pub key_pem: Vec<u8>,
    pub client_ca_pem: Vec<u8>,
}

impl AgentTls {
    /// Read the three PEM files (LAKE_AGENT_SERVER_TLS_CERT, _KEY, _CA).
    pub fn from_files(cert: &str, key: &str, ca: &str) -> anyhow::Result<Self> {
        let read = |p: &str| std::fs::read(p).with_context(|| format!("reading {p}"));
        Ok(AgentTls {
            cert_pem: read(cert)?,
            key_pem: read(key)?,
            client_ca_pem: read(ca)?,
        })
    }
}

#[derive(Clone)]
struct AgentService {
    scheduler: SchedulerService,
    tick: Duration,
    /// Hybrid only: Iceberg metadata relayed over agent streams.
    relay: Option<Arc<AgentRelay>>,
    registry: Arc<AgentRegistry>,
    data_planes: DataPlaneService,
}

/// The agent's identity: CN of the verified client certificate.
fn agent_identity<T>(req: &Request<T>) -> Result<String, Status> {
    let certs = req
        .peer_certs()
        .ok_or_else(|| Status::unauthenticated("a client certificate is required"))?;
    let der = certs
        .first()
        .ok_or_else(|| Status::unauthenticated("a client certificate is required"))?;
    let (_, cert) = x509_parser::parse_x509_certificate(der.as_ref())
        .map_err(|_| Status::unauthenticated("unreadable client certificate"))?;
    let cn = cert
        .subject()
        .iter_common_name()
        .next()
        .and_then(|cn| cn.as_str().ok())
        .filter(|cn| !cn.is_empty())
        .ok_or_else(|| Status::unauthenticated("the client certificate has no CN"))?;
    Ok(cn.to_string())
}

impl AgentService {
    /// R-11: only a registered, unrevoked identity, on one stream at a
    /// time. Returns the agent's data plane.
    async fn admit(&self, agent: &str) -> Result<uuid::Uuid, Status> {
        let open = self.registry.is_open(agent);
        let decided = self.data_planes.admit(agent, open).await.map_err(|e| {
            tracing::warn!(%agent, error = %e, "agent admission failed");
            Status::unavailable("agent admission is unavailable; retry")
        })?;
        decided
            .map(|a| a.data_plane_id)
            .map_err(|r| refusal(agent, r))
    }
}

/// The agent.proto status of a refused connect.
fn refusal(agent: &str, refusal: Refusal) -> Status {
    tracing::info!(%agent, ?refusal, "refused an agent stream");
    match refusal {
        Refusal::NotRegistered => Status::permission_denied(
            "this agent identity is not registered on any data plane, or was revoked",
        ),
        Refusal::Duplicate => {
            Status::already_exists("an agent with this identity already has an open stream")
        }
    }
}

#[tonic::async_trait]
impl AgentControl for AgentService {
    type ConnectStream = ReceiverStream<Result<ControlMessage, Status>>;

    async fn connect(
        &self,
        request: Request<Streaming<AgentMessage>>,
    ) -> Result<Response<Self::ConnectStream>, Status> {
        let agent = agent_identity(&request)?;
        let plane = self.admit(&agent).await?;
        let inbound = request.into_inner();
        let (out, rx) = mpsc::channel(64);
        let session = session::Session::new(agent, self.scheduler.clone(), out, self.tick)
            .with_relay(self.relay.clone())
            .with_registry(self.registry.clone())
            .with_admission(plane, self.data_planes.clone());
        tokio::spawn(session.run(inbound));
        Ok(Response::new(ReceiverStream::new(rx)))
    }
}

/// What the stream server serves: the scheduler, and in hybrid the relay.
#[derive(Clone)]
pub struct StreamServices {
    pub scheduler: SchedulerService,
    pub relay: Option<Arc<AgentRelay>>,
    /// Open streams, for getDataPlanes.
    pub registry: Arc<AgentRegistry>,
    /// Admission of connecting agents (R-11).
    pub data_planes: DataPlaneService,
}

/// Bind the listener now (so a bad address fails at startup) and serve in
/// the background. Returns the bound address.
pub async fn spawn(
    listen: SocketAddr,
    tls: AgentTls,
    services: StreamServices,
    tick: Duration,
) -> anyhow::Result<SocketAddr> {
    let identity = Identity::from_pem(&tls.cert_pem, &tls.key_pem);
    let config = ServerTlsConfig::new()
        .identity(identity)
        .client_ca_root(Certificate::from_pem(&tls.client_ca_pem));
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding the agent listener {listen}"))?;
    let bound = listener.local_addr()?;
    let server = Server::builder()
        .tls_config(config)
        .context("agent TLS configuration")?
        .add_service(AgentControlServer::new(AgentService {
            scheduler: services.scheduler,
            tick,
            relay: services.relay,
            registry: services.registry,
            data_planes: services.data_planes,
        }));
    tokio::spawn(async move {
        if let Err(e) = server
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await
        {
            tracing::error!(error = %e, "agent stream server stopped");
        }
    });
    Ok(bound)
}
