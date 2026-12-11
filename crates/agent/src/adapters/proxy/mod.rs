//! The hybrid catalog proxy (architecture.yaml components.data_plane_agent):
//! workers launched by this agent attach it as their Iceberg REST endpoint.
//! It forwards every call to the metastore unchanged and, in responses that
//! carry a signed storage grant, verifies the grant and puts credentials it
//! minted in its place. It listens on loopback only (`listen`).

pub mod grant;
pub mod listen;
pub mod rewrite;

use crate::ports::{CredentialMinter, MintedCredential};
use grant::GrantVerifier;
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::http::request::Parts;
use hyper::{HeaderMap, Request, Response, StatusCode};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// Hop-by-hop and framing headers are never forwarded; `accept-encoding`
/// is dropped so catalog responses arrive uncompressed and can be read.
const REQUEST_SKIPPED: &[&str] = &[
    "host",
    "content-length",
    "connection",
    "keep-alive",
    "transfer-encoding",
    "accept-encoding",
];
const RESPONSE_SKIPPED: &[&str] = &[
    "content-length",
    "connection",
    "keep-alive",
    "transfer-encoding",
    "content-encoding",
];

/// Why the proxy answered on its own, as an Iceberg REST error.
#[derive(Debug)]
pub struct ProxyFailure {
    status: StatusCode,
    kind: &'static str,
    message: String,
}

impl ProxyFailure {
    fn new(status: StatusCode, kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            kind,
            message: message.into(),
        }
    }

    fn response(&self) -> Response<Full<Bytes>> {
        let body = json!({"error": {
            "message": self.message,
            "type": self.kind,
            "code": self.status.as_u16(),
        }});
        let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
        *response.status_mut() = self.status;
        if let Ok(value) = "application/json".parse() {
            response.headers_mut().insert("content-type", value);
        }
        response
    }
}

pub struct CatalogProxy {
    /// The metastore's HTTP base, e.g. http://127.0.0.1:8480.
    upstream: String,
    http: reqwest::Client,
    verifier: GrantVerifier,
    minter: Arc<dyn CredentialMinter>,
}

fn copy_headers(from: &HeaderMap, skipped: &[&str], to: &mut HeaderMap) {
    for (name, value) in from {
        if !skipped.contains(&name.as_str()) {
            to.append(name.clone(), value.clone());
        }
    }
}

impl CatalogProxy {
    pub fn new(upstream: &str, verifier: GrantVerifier, minter: Arc<dyn CredentialMinter>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .unwrap_or_default();
        Self {
            upstream: upstream.trim_end_matches('/').to_string(),
            http,
            verifier,
            minter,
        }
    }

    /// One worker request, answered from the metastore's response.
    pub async fn handle(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let (parts, body) = request.into_parts();
        let body = match body.collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(_) => {
                let failure = ProxyFailure::new(
                    StatusCode::BAD_REQUEST,
                    "BadRequestException",
                    "unreadable request body",
                );
                return failure.response();
            }
        };
        match self.forward(&parts, body).await {
            Ok(response) => response,
            Err(failure) => {
                tracing::warn!(path = %parts.uri.path(), error = %failure.message, "catalog proxy refused a response");
                failure.response()
            }
        }
    }

    async fn forward(
        &self,
        parts: &Parts,
        body: Bytes,
    ) -> Result<Response<Full<Bytes>>, ProxyFailure> {
        let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
        let mut headers = HeaderMap::new();
        copy_headers(&parts.headers, REQUEST_SKIPPED, &mut headers);
        let upstream = self
            .http
            .request(parts.method.clone(), format!("{}{path}", self.upstream))
            .headers(headers)
            .body(body)
            .send()
            .await
            .map_err(|_| {
                ProxyFailure::new(
                    StatusCode::BAD_GATEWAY,
                    "ServiceUnavailableException",
                    "the catalog is unreachable",
                )
            })?;
        let status = upstream.status();
        let upstream_headers = upstream.headers().clone();
        let bytes = upstream.bytes().await.map_err(|_| {
            ProxyFailure::new(
                StatusCode::BAD_GATEWAY,
                "ServiceUnavailableException",
                "the catalog response was cut short",
            )
        })?;
        let bytes = if rewrite::carries_credentials(&parts.method, parts.uri.path()) {
            self.swap_grants(bytes).await?
        } else {
            bytes
        };
        let mut response = Response::new(Full::new(bytes));
        *response.status_mut() = status;
        copy_headers(&upstream_headers, RESPONSE_SKIPPED, response.headers_mut());
        Ok(response)
    }

    /// A loadTable / createTable response with every signed grant in its
    /// credential fields replaced by minted credentials; unchanged when it
    /// carries none.
    pub async fn swap_grants(&self, body: Bytes) -> Result<Bytes, ProxyFailure> {
        let marker = rewrite::STORAGE_GRANT_KEY.as_bytes();
        if !body.windows(marker.len()).any(|w| w == marker) {
            return Ok(body);
        }
        let Ok(mut value) = serde_json::from_slice::<Value>(&body) else {
            return Ok(body);
        };
        let mut minted = HashMap::new();
        for token in rewrite::grant_tokens(&value) {
            let credential = self.mint_for(&token).await?;
            minted.insert(token, credential);
        }
        rewrite::replace_grants(&mut value, &minted);
        Ok(Bytes::from(value.to_string()))
    }

    async fn mint_for(&self, token: &str) -> Result<MintedCredential, ProxyFailure> {
        let now = chrono::Utc::now().timestamp();
        let grant = self.verifier.verify(token, now).map_err(|e| {
            ProxyFailure::new(StatusCode::FORBIDDEN, "ForbiddenException", e.to_string())
        })?;
        let credential = self.minter.mint(&grant).await.map_err(|e| {
            tracing::warn!(error = %e, "minting storage credentials failed");
            ProxyFailure::new(
                StatusCode::BAD_GATEWAY,
                "ServiceUnavailableException",
                "could not mint storage credentials",
            )
        })?;
        tracing::info!(principal = %grant.principal, table_id = %grant.table_id, write = grant.write, "storage grant swapped for minted credentials");
        Ok(credential)
    }
}

#[cfg(test)]
mod tests;
