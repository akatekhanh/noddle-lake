//! The relayed Iceberg metadata files, read and written with the agent's own
//! S3 identity (hybrid). Path-style requests against one endpoint.

use super::http_client;
use super::sigv4::{SignedRequest, SigningKey, sign, uri_encode};
use crate::config::StorageIdentity;
use crate::domain::grant::split_prefix;
use crate::ports::{MetadataFiles, StorageError};
use chrono::Utc;

pub struct S3Files {
    http: reqwest::Client,
    identity: StorageIdentity,
}

fn fail(e: impl std::fmt::Display) -> StorageError {
    StorageError(e.to_string())
}

impl S3Files {
    pub fn new(identity: StorageIdentity) -> Self {
        Self {
            http: http_client(),
            identity,
        }
    }

    async fn send(
        &self,
        method: reqwest::Method,
        location: &str,
        body: Vec<u8>,
    ) -> Result<reqwest::Response, StorageError> {
        let (bucket, key) =
            split_prefix(location).ok_or_else(|| StorageError("not an s3 location".into()))?;
        let url = reqwest::Url::parse(&format!(
            "{}/{bucket}/{}",
            self.identity.endpoint.trim_end_matches('/'),
            uri_encode(key, true)
        ))
        .map_err(fail)?;
        self.send_url(method, url, body).await
    }

    /// The plane's bucket, path style, with `query` (already encoded the
    /// way SigV4 canonicalises it, so the signed and sent texts agree).
    pub(super) fn bucket_url(&self, query: &str) -> Result<reqwest::Url, StorageError> {
        reqwest::Url::parse(&format!(
            "{}/{}?{query}",
            self.identity.endpoint.trim_end_matches('/'),
            self.identity.bucket
        ))
        .map_err(fail)
    }

    /// Signs and sends one request to `url` with the agent's identity.
    pub(super) async fn send_url(
        &self,
        method: reqwest::Method,
        url: reqwest::Url,
        body: Vec<u8>,
    ) -> Result<reqwest::Response, StorageError> {
        let key = SigningKey {
            access_key: &self.identity.access_key,
            secret_key: &self.identity.secret_key,
            session_token: None,
            region: &self.identity.region,
            service: "s3",
        };
        let signed = SignedRequest {
            method: method.as_str(),
            url: &url,
            extra: &[],
            payload: &body,
        };
        let mut request = self.http.request(method.clone(), url.clone());
        for (name, value) in sign(&signed, &key, Utc::now()) {
            request = request.header(name, value);
        }
        request.body(body).send().await.map_err(fail)
    }
}

impl S3Files {
    /// Deletes one object (`s3://bucket/key`); a missing one counts as
    /// deleted (S3 answers 204 either way).
    pub async fn delete(&self, location: &str) -> Result<(), StorageError> {
        let response = self.send(reqwest::Method::DELETE, location, vec![]).await?;
        let status = response.status();
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        Err(StorageError(format!("DELETE returned {status}")))
    }
}

#[async_trait::async_trait]
impl MetadataFiles for S3Files {
    fn bucket(&self) -> &str {
        &self.identity.bucket
    }

    async fn write(&self, location: &str, content: Vec<u8>) -> Result<(), StorageError> {
        let response = self.send(reqwest::Method::PUT, location, content).await?;
        match response.status().is_success() {
            true => Ok(()),
            false => Err(StorageError(format!("PUT returned {}", response.status()))),
        }
    }

    async fn read(&self, location: &str) -> Result<Vec<u8>, StorageError> {
        let response = self.send(reqwest::Method::GET, location, vec![]).await?;
        if !response.status().is_success() {
            return Err(StorageError(format!("GET returned {}", response.status())));
        }
        Ok(response.bytes().await.map_err(fail)?.to_vec())
    }
}
