//! S3 adapter: the MetadataStore port (Iceberg metadata files written by the
//! service identity) over a minimal path-style S3 client.

mod purge;

use std::time::Duration;

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::Utc;

use super::sigv4::{SignedRequest, SigningKey, sign, uri_encode};
use lake_catalog::domain::securable::split_s3_url;
use lake_catalog::ports::MetadataStore;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

pub use purge::S3Purge;

/// Credentials for one S3 identity (service keys, or vended session keys).
#[derive(Clone, Debug)]
pub struct S3Credentials {
    pub access_key: String,
    pub secret_key: String,
    pub session_token: Option<String>,
}

#[derive(Clone)]
pub struct S3Client {
    http: reqwest::Client,
    endpoint: String,
    region: String,
    creds: S3Credentials,
}

impl S3Client {
    pub fn new(endpoint: &str, region: &str, creds: S3Credentials) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(S3Client {
            http,
            endpoint: endpoint.trim_end_matches('/').to_string(),
            region: region.to_string(),
            creds,
        })
    }

    async fn send(
        &self,
        method: reqwest::Method,
        bucket: &str,
        key: &str,
        body: Vec<u8>,
    ) -> Result<reqwest::Response> {
        let path = if key.is_empty() {
            format!("/{bucket}")
        } else {
            format!("/{bucket}/{}", uri_encode(key, true))
        };
        let url =
            reqwest::Url::parse(&format!("{}{path}", self.endpoint)).context("S3 endpoint")?;
        let signing = SigningKey {
            access_key: &self.creds.access_key,
            secret_key: &self.creds.secret_key,
            session_token: self.creds.session_token.as_deref(),
            region: &self.region,
            service: "s3",
        };
        let signed = SignedRequest {
            method: method.as_str(),
            url: &url,
            extra: &[],
            payload: &body,
        };
        let headers = sign(&signed, &signing, Utc::now());
        let mut req = self.http.request(method, url).body(body);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        Ok(req.send().await?)
    }

    /// PUT an object; returns the HTTP status (callers decide what is an error).
    pub async fn put(&self, bucket: &str, key: &str, body: Vec<u8>) -> Result<reqwest::StatusCode> {
        Ok(self
            .send(reqwest::Method::PUT, bucket, key, body)
            .await?
            .status())
    }

    /// GET an object: Ok(Some(bytes)), Ok(None) on 404, Err(status) otherwise.
    pub async fn get(
        &self,
        bucket: &str,
        key: &str,
    ) -> Result<std::result::Result<Vec<u8>, reqwest::StatusCode>> {
        let resp = self
            .send(reqwest::Method::GET, bucket, key, Vec::new())
            .await?;
        let status = resp.status();
        if status.is_success() {
            Ok(Ok(resp.bytes().await?.to_vec()))
        } else {
            Ok(Err(status))
        }
    }

    /// Create the bucket if it does not exist yet.
    pub async fn ensure_bucket(&self, bucket: &str) -> Result<()> {
        let resp = self
            .send(reqwest::Method::PUT, bucket, "", Vec::new())
            .await?;
        let status = resp.status();
        if status.is_success() || status == reqwest::StatusCode::CONFLICT {
            return Ok(());
        }
        let text = resp.text().await.unwrap_or_default();
        if text.contains("BucketAlreadyOwnedByYou") || text.contains("BucketAlreadyExists") {
            return Ok(());
        }
        bail!("creating bucket {bucket} failed ({status}): {text}")
    }
}

/// MetadataStore over the service identity.
pub struct S3MetadataStore {
    client: S3Client,
}

impl S3MetadataStore {
    pub fn new(client: S3Client) -> Self {
        S3MetadataStore { client }
    }
}

fn object_of(location: &str) -> AppResult<(String, String)> {
    let (bucket, prefix) = split_s3_url(location)?;
    let key = prefix.trim_end_matches('/').to_string();
    if key.is_empty() {
        return Err(AppError::invalid(format!(
            "not an object location: {location}"
        )));
    }
    Ok((bucket, key))
}

#[async_trait]
impl MetadataStore for S3MetadataStore {
    async fn write(&self, _tenant: Tenant, location: &str, body: Vec<u8>) -> AppResult<()> {
        let (bucket, key) = object_of(location)?;
        let status = self.client.put(&bucket, &key, body).await?;
        if !status.is_success() {
            return Err(AppError::internal(format!(
                "writing {location} failed with {status}"
            )));
        }
        Ok(())
    }

    async fn read(&self, _tenant: Tenant, location: &str) -> AppResult<Vec<u8>> {
        let (bucket, key) = object_of(location)?;
        match self.client.get(&bucket, &key).await? {
            Ok(bytes) => Ok(bytes),
            Err(status) => Err(AppError::internal(format!(
                "reading {location} failed with {status}"
            ))),
        }
    }
}
