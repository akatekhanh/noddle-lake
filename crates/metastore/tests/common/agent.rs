//! A fake data-plane agent: dials the metastore's agent stream over mutual
//! TLS and speaks agent.proto by hand, so tests control every message.

use std::time::Duration;

use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::Streaming;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Identity};

use super::pki::{Pem, Pki};

#[allow(clippy::all, clippy::pedantic)]
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/client/noddle.lake.agent.v1.rs"));
}

use proto::agent_control_client::AgentControlClient;
use proto::agent_message::Body as In;
use proto::control_message::Body as Out;
use proto::{AgentMessage, ClaimJob, ClaimResult, ControlMessage, Heartbeat, Hello, Welcome};

pub struct FakeAgent {
    tx: mpsc::Sender<AgentMessage>,
    rx: Streaming<ControlMessage>,
    pub welcome: Welcome,
}

async fn channel(
    port: u16,
    ca: &str,
    identity: Option<&Pem>,
) -> Result<Channel, tonic::transport::Error> {
    let mut tls = ClientTlsConfig::new()
        .ca_certificate(Certificate::from_pem(ca))
        .domain_name("localhost");
    if let Some(id) = identity {
        tls = tls.identity(Identity::from_pem(&id.cert, &id.key));
    }
    Channel::from_shared(format!("https://127.0.0.1:{port}"))
        .unwrap()
        .tls_config(tls)?
        .connect_timeout(Duration::from_secs(5))
        .connect()
        .await
}

/// Open a stream as `identity` (None: no client certificate) and say Hello.
pub async fn open(
    port: u16,
    pki: &Pki,
    identity: Option<&Pem>,
) -> Result<(mpsc::Sender<AgentMessage>, Streaming<ControlMessage>), String> {
    let channel = channel(port, &pki.ca_pem, identity)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let (tx, rx) = mpsc::channel(16);
    let hello = Hello {
        agent_version: "test".into(),
        capabilities: vec!["duckdb".into()],
        free_slots: 0,
    };
    tx.send(AgentMessage {
        body: Some(In::Hello(hello)),
    })
    .await
    .unwrap();
    let response = AgentControlClient::new(channel)
        .connect(ReceiverStream::new(rx))
        .await
        .map_err(|s| format!("{s:?}"))?;
    Ok((tx, response.into_inner()))
}

impl FakeAgent {
    pub async fn connect(port: u16, pki: &Pki, cn: &str) -> FakeAgent {
        let id = pki.client(cn);
        let (tx, mut rx) = open(port, pki, Some(&id)).await.unwrap();
        let first = rx.message().await.unwrap().and_then(|m| m.body);
        let Some(Out::Welcome(welcome)) = first else {
            panic!("expected Welcome, got {first:?}");
        };
        FakeAgent { tx, rx, welcome }
    }

    pub async fn send(&self, body: In) {
        self.tx
            .send(AgentMessage { body: Some(body) })
            .await
            .unwrap();
    }

    pub async fn claim(&self, job_id: &str) {
        self.send(In::Claim(ClaimJob {
            job_id: job_id.into(),
        }))
        .await;
    }

    pub async fn heartbeat(&self, running: &[&str]) {
        let hb = Heartbeat {
            running_job_ids: running.iter().map(|s| s.to_string()).collect(),
            free_slots: 0,
        };
        self.send(In::Heartbeat(hb)).await;
    }

    /// The next message matching `pick`, skipping offers and the like.
    pub async fn next<T>(&mut self, pick: impl Fn(Out) -> Option<T>) -> T {
        let wait = async {
            loop {
                let msg = self.rx.message().await.unwrap().expect("stream ended");
                if let Some(t) = msg.body.and_then(&pick) {
                    return t;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .expect("no reply in 10s")
    }

    pub async fn claim_result(&mut self) -> ClaimResult {
        self.next(|b| match b {
            Out::ClaimResult(r) => Some(r),
            _ => None,
        })
        .await
    }
}
