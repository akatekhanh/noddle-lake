//! The proxy's listener: 127.0.0.1 only, by construction (the caller picks
//! a port, never an address). This is the agent's only listening socket;
//! tests/outbound_only.rs keeps it that way (P-BOUNDARY-01).

use super::CatalogProxy;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

/// Binds 127.0.0.1:`port` (0 = any free port) and serves in the background.
/// Returns the bound address.
pub async fn serve(proxy: Arc<CatalogProxy>, port: u16) -> anyhow::Result<SocketAddr> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let bound = listener.local_addr()?;
    tokio::spawn(accept_loop(listener, proxy));
    Ok(bound)
}

async fn accept_loop(listener: TcpListener, proxy: Arc<CatalogProxy>) {
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(e) => {
                tracing::warn!(error = %e, "catalog proxy accept failed");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let proxy = proxy.clone();
        tokio::spawn(async move {
            let service = service_fn(move |request| {
                let proxy = proxy.clone();
                async move { Ok::<_, Infallible>(proxy.handle(request).await) }
            });
            let connection = http1::Builder::new().serve_connection(TokioIo::new(stream), service);
            if let Err(e) = connection.await {
                tracing::debug!(error = %e, "catalog proxy connection ended");
            }
        });
    }
}
